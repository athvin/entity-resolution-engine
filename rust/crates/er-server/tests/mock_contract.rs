//! The mock-vs-router contract gate.
//!
//! `frontend/tests/mock-erserver/server.mjs` stands in for this server in the
//! Playwright tier: the browser never reaches er-server, so a BFF route's
//! upstream call is answered by the mock. That makes the mock a *claim about
//! this server's API* — and an unchecked one. When the mock serves a route the
//! real router does not, every frontend tier passes while the product fails in
//! a real deployment.
//!
//! That is not hypothetical. The CSV upload path (`POST /v1/orgs/{org}/imports`)
//! had a complete BFF handler and a mock that answered it, while the router
//! registered only `get(imports_list)` and the server had no multipart support
//! at all. It was green in every tier and 405d in the cluster. This test is the
//! gate that would have caught it, so the class cannot come back.
//!
//! Fixture guards must not serve what the router lacks. A generated OpenAPI
//! fallback covers the remaining operations with schema-valid responses, so
//! coverage is bidirectional without hand-writing a fixture for every route.
//!
//! Runs under plain `make check` (no Postgres, no network): both inputs are
//! source text compiled in.

use std::collections::{BTreeMap, BTreeSet};

/// This server's router, as source. The route table is the authority the mock is
/// checked against.
const ROUTER_SRC: &str = concat!(
    include_str!("../src/lib.rs"),
    "\n",
    include_str!("../src/web_unmerge.rs"),
    "\n",
    include_str!("../src/web_merge.rs"),
);

/// The frontend's stand-in for this server.
const MOCK_SRC: &str = include_str!("../../../../frontend/tests/mock-erserver/server.mjs");
const OPENAPI: &str = include_str!("../../../../frontend/src/lib/api/openapi.json");

/// Path shape -> methods served at it. `{param}` names are erased so the two
/// sources' different spellings (`{org}` vs a regex capture) compare equal.
type Routes = BTreeMap<String, BTreeSet<String>>;

/// Erase path-parameter names: `/v1/orgs/{org}/jobs/{job_id}` -> `/v1/orgs/{}/jobs/{}`.
fn erase_params(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut depth = 0usize;
    for ch in path.chars() {
        match ch {
            '{' => {
                depth += 1;
                if depth == 1 {
                    out.push_str("{}");
                }
            }
            '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Read the shared registrations, preserving this gate's erased-parameter view.
fn router_routes(src: &str) -> Routes {
    let mut out: Routes = BTreeMap::new();
    for route in er_api_spec::routes(src) {
        let verbs = er_api_spec::verbs_in(route.handlers);
        if !verbs.is_empty() {
            out.entry(erase_params(route.path))
                .or_default()
                .extend(verbs);
        }
    }
    out
}

/// Expand a literal alternation group into one shape per alternative:
/// `/records/(protect|unprotect)` is two real paths, not a parameter.
fn expand_alternations(shape: &str) -> Vec<String> {
    let Some(open) = shape.find('(') else {
        return vec![shape.to_string()];
    };
    let Some(close_rel) = shape[open..].find(')') else {
        return vec![shape.to_string()];
    };
    let close = open + close_rel;
    let group = &shape[open + 1..close];
    let literal_alternation = group.contains('|')
        && group
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '|' || c == '-' || c == '_');
    if !literal_alternation {
        // Collapse this group to a parameter and keep scanning after it.
        let head = format!("{}{{}}", &shape[..open]);
        return expand_alternations(&shape[close + 1..])
            .into_iter()
            .map(|tail| format!("{head}{tail}"))
            .collect();
    }
    let mut out = Vec::new();
    for alt in group.split('|') {
        let head = format!("{}{alt}", &shape[..open]);
        for tail in expand_alternations(&shape[close + 1..]) {
            out.push(format!("{head}{tail}"));
        }
    }
    out
}

/// A route guard in the mock, in every spelling prettier leaves it in: the
/// `if (` at the start of a line, an optional `req.method === "M" &&` before
/// the match, the `/^…$/` literal (prettier never splits a regex literal), and
/// the `.exec(path)` call, whose argument moves onto a line of its own, with a
/// trailing comma, once the guard outgrows the print width. Anchoring on a
/// line that starts with `if (` is also what keeps a comment that quotes a
/// guard from reading as one.
const GUARD: &str = r#"(?m)^(?P<indent>[ \t]*)if \(\s*(?:req\.method === "[A-Z]+" &&\s*)?\(match =\s*/\^(?P<pattern>[^\n]*?)\$/\.exec\(\s*path\s*,?\s*\)"#;

/// A method a guard's statement checks.
const METHOD: &str = r#"req\.method === "([A-Z]+)""#;

/// Every `.exec(path` call on a route literal, read or not.
const CALL_SITE: &str = r"\$/\.exec\(\s*path\b";

/// What the parser made of the mock: the routes it answers, and every call
/// site it could not read as a guard, each with its line and why.
struct MockParse {
    routes: Routes,
    unread: Vec<String>,
}

/// The 1-based line holding byte `at`.
fn line_of(src: &str, at: usize) -> usize {
    src[..at].matches('\n').count() + 1
}

/// Whether byte `at` sits on a comment line: one whose text starts `//`, `/*`
/// or `*` (a block comment's continuation).
fn on_comment_line(src: &str, at: usize) -> bool {
    let start = src[..at].rfind('\n').map_or(0, |n| n + 1);
    let head = src[start..at].trim_start();
    head.starts_with("//") || head.starts_with("/*") || head.starts_with('*')
}

/// Parse the routes the mock answers from its guards, and say which call
/// sites it could not read. A guard's methods are every `req.method === "M"`
/// in its statement — before the match, after it, or dispatched inside its
/// block — which runs to the `}` at the guard's own indentation, or to the
/// next guard.
fn parse_mock(src: &str) -> MockParse {
    let guard = regex_lite::Regex::new(GUARD).expect("GUARD is a valid pattern");
    let method = regex_lite::Regex::new(METHOD).expect("METHOD is a valid pattern");
    let call_site = regex_lite::Regex::new(CALL_SITE).expect("CALL_SITE is a valid pattern");

    let guards: Vec<regex_lite::Captures<'_>> = guard.captures_iter(src).collect();
    let mut routes: Routes = BTreeMap::new();
    let mut unread = Vec::new();
    for (k, caps) in guards.iter().enumerate() {
        let whole = caps.get(0).expect("group 0 always matches");
        let close = format!("\n{}}}", &caps["indent"]);
        let next = guards
            .get(k + 1)
            .and_then(|c| c.get(0))
            .map_or(src.len(), |m| m.start());
        let end = src[whole.end()..]
            .find(&close)
            .map_or(src.len(), |rel| whole.end() + rel)
            .min(next);
        let methods: BTreeSet<String> = method
            .captures_iter(&src[whole.start()..end])
            .map(|m| m[1].to_string())
            .collect();
        if methods.is_empty() {
            unread.push(format!(
                "line {}: a guard whose statement checks no `req.method`",
                line_of(src, whole.start())
            ));
            continue;
        }
        for shape in expand_alternations(&caps["pattern"].replace("\\/", "/")) {
            // The server accepts the BFF's `{id}:action` spelling by rewriting it
            // before routing, so normalize through the real rule.
            let shape = er_server::rewrite_action_path(&shape).unwrap_or(shape);
            routes
                .entry(shape)
                .or_default()
                .extend(methods.iter().cloned());
        }
    }

    // Every call site outside a comment must be one of the guards read above.
    // One that is not is a route this gate would otherwise skip in silence.
    for site in call_site.find_iter(src) {
        let at = site.start();
        let read = guards
            .iter()
            .filter_map(|c| c.get(0))
            .any(|m| m.start() <= at && at < m.end());
        if !read && !on_comment_line(src, at) {
            unread.push(format!(
                "line {}: a `.exec(path)` the parser cannot read as a guard",
                line_of(src, at)
            ));
        }
    }
    MockParse { routes, unread }
}

#[test]
fn the_mock_serves_no_route_the_router_lacks() {
    let router = router_routes(ROUTER_SRC);
    let MockParse {
        routes: mock,
        unread,
    } = parse_mock(MOCK_SRC);

    // A call site the parser cannot read is a route this gate would skip
    // without a word — the defect #1745 found sixteen of.
    assert!(
        unread.is_empty(),
        "frontend/tests/mock-erserver/server.mjs has {} route call site(s) this gate \
         cannot read, so it would check nothing about them:\n  {}\n\nWrite the guard \
         as `if ((match = /^…$/.exec(path)) && req.method === \"M\")` (prettier may \
         wrap it), or teach `GUARD` the new spelling and add it to `GUARD_FIXTURE`.",
        unread.len(),
        unread.join("\n  ")
    );

    // Guard the parsers themselves: a silent regression to zero would make this
    // gate vacuous, which is the failure mode it exists to prevent.
    assert!(
        router.len() > 40,
        "router parse looks broken: {} shapes",
        router.len()
    );
    assert!(
        mock.len() > 30,
        "mock parse looks broken: {} shapes",
        mock.len()
    );

    let mut violations: Vec<String> = Vec::new();
    for (shape, methods) in &mock {
        for method in methods {
            match router.get(shape) {
                None => violations.push(format!(
                    "{method} {shape} — the mock answers it; the router has no such path"
                )),
                Some(served) if !served.contains(method) => violations.push(format!(
                    "{method} {shape} — the mock answers it; the router serves only {}",
                    served.iter().cloned().collect::<Vec<_>>().join(", ")
                )),
                Some(_) => {}
            }
        }
    }

    assert!(
        violations.is_empty(),
        "the frontend mock claims {} route(s) this server does not serve, so the \
         Playwright tier is green on an API that does not exist:\n  {}\n\nEither \
         implement the route here or stop answering it in \
         frontend/tests/mock-erserver/server.mjs.",
        violations.len(),
        violations.join("\n  ")
    );
}

/// The generated fallback covers every operation through the same OpenAPI
/// document the TypeScript client consumes. Fixture handlers may override it,
/// but no router operation can fall through to an undocumented 404.
#[test]
fn the_generated_mock_fallback_covers_every_router_operation() {
    assert!(
        MOCK_SRC.contains("generatedResponse(req.method, path)"),
        "server.mjs must call the OpenAPI fallback before its final 404"
    );
    let document: serde_json::Value = serde_json::from_str(OPENAPI).expect("OpenAPI parses");
    let paths = document["paths"].as_object().expect("paths is an object");
    let documented: Routes = paths
        .iter()
        .map(|(path, operations)| {
            let methods = operations
                .as_object()
                .expect("path operations are an object")
                .keys()
                .filter(|method| {
                    matches!(method.as_str(), "get" | "post" | "put" | "patch" | "delete")
                })
                .map(|method| method.to_uppercase())
                .collect();
            (erase_params(path), methods)
        })
        .collect();
    let hand_written = parse_mock(MOCK_SRC).routes;
    let router = router_routes(ROUTER_SRC);
    let missing: Vec<String> = router
        .iter()
        .flat_map(|(shape, methods)| methods.iter().map(move |method| (shape, method)))
        .filter(|(shape, method)| {
            let generated = documented
                .get(*shape)
                .is_some_and(|served| served.contains(*method));
            let fixture = hand_written
                .get(*shape)
                .is_some_and(|served| served.contains(*method));
            !generated && !fixture
        })
        .map(|(shape, method)| format!("{method} {shape}"))
        .collect();
    assert!(
        missing.is_empty(),
        "router operation(s) neither the hand-written mock nor the OpenAPI-generated fallback can answer:\n  {}",
        missing.join("\n  ")
    );
}

/// Every spelling a route guard takes in the mock, as prettier leaves it, plus
/// the two comments that once fooled the parser. Each guard here has a twin in
/// `server.mjs`; a spelling missing from this fixture is one the gate may skip.
const GUARD_FIXTURE: &str = r#"
    if ((match = /^\/v1\/orgs\/([^/]+)\/one$/.exec(path)) && req.method === "GET") {
      return send(res, 200, {});
    }
    if (
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/two\/([^/]+)\/wrapped$/.exec(
        path,
      )) &&
      req.method === "POST"
    ) {
      return send(res, 202, {});
    }
    if (
      (match =
        /^\/v1\/orgs\/([^/]+)\/datasets\/(?:[^/]+)\/three\/(apply|unapply)$/.exec(
          path,
        )) &&
      req.method === "PUT"
    ) {
      return send(res, 200, {});
    }
    if (
      req.method === "POST" &&
      (match = /^\/v1\/orgs\/([^/]+)\/datasets\/([^/]+)\/four$/.exec(path))
    ) {
      return send(res, 200, {});
    }
    // A comment that quotes a guard's literal, `$/.exec(path)`, is not a guard,
    // and neither is this: if ((match = /^\/ghost$/.exec(path)) && req.method === "DELETE") {
    if ((match = /^\/v1\/orgs\/([^/]+)\/things\/([^/]+)$/.exec(path))) {
      const row = rows.find((r) => r.id === match[2]);
      if (req.method === "GET") return send(res, 200, row);
      if (req.method === "PATCH") {
        return send(res, 200, row);
      }
    }
    if ((match = /^\/v1\/orgs\/([^/]+)\/reviews\/([^/:]+):resolve$/.exec(path)) && req.method === "POST") {
      return send(res, 200, {});
    }
"#;

/// The shapes and methods `GUARD_FIXTURE` serves.
fn fixture_routes() -> Routes {
    [
        ("/v1/orgs/{}/one", &["GET"][..]),
        ("/v1/orgs/{}/datasets/{}/two/{}/wrapped", &["POST"]),
        ("/v1/orgs/{}/datasets/{}/three/apply", &["PUT"]),
        ("/v1/orgs/{}/datasets/{}/three/unapply", &["PUT"]),
        ("/v1/orgs/{}/datasets/{}/four", &["POST"]),
        ("/v1/orgs/{}/things/{}", &["GET", "PATCH"]),
        ("/v1/orgs/{}/reviews/{}/resolve", &["POST"]),
    ]
    .into_iter()
    .map(|(shape, methods)| {
        (
            shape.to_string(),
            methods.iter().map(|m| (*m).to_string()).collect(),
        )
    })
    .collect()
}

/// The gate is only as good as its parser, and a parser that misses a
/// spelling reports nothing about it: the routes simply drop out, which reads
/// as a mock that agrees with the router. Sixteen guards prettier had wrapped
/// went unchecked that way (#1745), and a comment quoting the parser's own
/// literal produced two routes nobody served.
#[test]
fn the_parser_reads_every_guard_spelling_and_no_comment() {
    let parsed = parse_mock(GUARD_FIXTURE);
    assert_eq!(parsed.routes, fixture_routes());
    assert!(parsed.unread.is_empty(), "{:?}", parsed.unread);
}

/// And a spelling it cannot read fails the gate by line, rather than
/// dropping the route the way the old parser dropped sixteen.
#[test]
fn the_parser_names_a_call_site_it_cannot_read() {
    let src = format!(
        "{GUARD_FIXTURE}    const hit = /^\\/v1\\/orgs\\/([^/]+)\\/odd$/.exec(path);\n    \
         if (hit && req.method === \"GET\") {{}}\n    \
         if ((match = /^\\/v1\\/orgs\\/([^/]+)\\/silent$/.exec(path))) {{\n      \
         return send(res, 200, {{}});\n    }}\n"
    );
    let parsed = parse_mock(&src);
    assert_eq!(parsed.routes, fixture_routes());
    let lines = GUARD_FIXTURE.lines().count();
    assert_eq!(
        parsed.unread,
        [
            // The appended lines start at `lines + 1`: the fixture opens
            // with a newline, so `lines()` counts one empty line first.
            format!(
                "line {}: a guard whose statement checks no `req.method`",
                lines + 3
            ),
            format!(
                "line {}: a `.exec(path)` the parser cannot read as a guard",
                lines + 1
            ),
        ]
    );
}
