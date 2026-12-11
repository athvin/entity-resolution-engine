//! Source-bound operation derivation for OpenAPI. The original artifact adapters
//! keep their established views; this consumer also needs signatures and local
//! response helpers, for which a Rust syntax tree avoids guessing across functions.

pub mod errors;
mod requests;
mod responses;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use syn::{Item, ItemFn, ItemStruct, spanned::Spanned};

use crate::{Envelope, path_params, role_of, routes, summary, tool_name, verbs_in};

/// One registered HTTP operation. Bodies describe transport and envelope shape,
/// not the typed response payloads owned by a later contract layer.
pub struct Operation {
    pub method: String,
    pub path: String,
    pub name: String,
    pub role: String,
    pub summary: String,
    pub params: Vec<Parameter>,
    pub request: Option<Request>,
    pub responses: Vec<Envelope>,
    /// Component schemas of the success body, when every success `Json(…)`
    /// names a registered type; empty for an envelope-level operation.
    pub response_schemas: Vec<Value>,
    /// What else the handler can answer (#1333): error statuses and the
    /// headers it reads or sets, derived from its source.
    pub surface: errors::Surface,
}

pub struct Request {
    pub media_type: &'static str,
    pub required: bool,
    pub schema: Value,
}

pub struct Parameter {
    pub name: String,
    /// `path` or `query`.
    pub location: &'static str,
    /// Always true for a path parameter; a query parameter is required only
    /// when its field is neither `Option` nor `#[serde(default)]`.
    pub required: bool,
    pub schema: Value,
    /// The query field's doc comment; none for a path parameter.
    pub description: Option<String>,
}

#[derive(Clone)]
struct Source<'a> {
    text: &'a str,
    functions: BTreeMap<String, ItemFn>,
    structs: BTreeMap<String, ItemStruct>,
}

impl<'a> Source<'a> {
    fn parse(text: &'a str) -> Result<Self, String> {
        let file = syn::parse_file(text).map_err(|e| format!("parse handler source: {e}"))?;
        let mut source = Self {
            text,
            functions: BTreeMap::new(),
            structs: BTreeMap::new(),
        };
        for item in file.items {
            match item {
                Item::Fn(f) => {
                    source.functions.insert(f.sig.ident.to_string(), f);
                }
                Item::Struct(s) => {
                    source.structs.insert(s.ident.to_string(), s);
                }
                _ => {}
            }
        }
        Ok(source)
    }

    fn snippet(&self, node: &impl Spanned) -> &str {
        &self.text[node.span().byte_range()]
    }
}

/// Derive every registration, including the separate attempt-token channel. Additional module source is injected
/// by the caller for qualified request types; registered wire schemas are the
/// only names permitted in component references. No file or network I/O occurs.
pub fn operations(
    source: &str,
    modules: &[(&str, &str)],
    wire_schemas: &BTreeSet<String>,
) -> Result<Vec<Operation>, String> {
    let parsed = Source::parse(source)?;
    let mut modules: BTreeMap<_, _> = modules
        .iter()
        .map(|(name, text)| Source::parse(text).map(|source| (*name, source)))
        .collect::<Result<_, _>>()?;
    modules.insert("crate", parsed.clone());
    let sources = std::iter::once(&parsed).chain(
        modules
            .iter()
            .filter(|(name, _)| **name != "crate")
            .map(|(_, source)| source),
    );
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for source in sources {
        for Registration {
            method,
            path,
            handler,
            function,
            role,
            docs,
        } in registrations(source)?
        {
            if !seen.insert((path, method.clone())) {
                return Err(format!("duplicate {method} {path}"));
            }
            let summary = if role == "attempt" {
                docs.split(" (`").next().unwrap_or("").trim().to_string()
            } else {
                summary(&docs)
            };
            if summary.is_empty() {
                return Err(format!("missing summary on {handler}"));
            }
            let request = requests::derive(source, &modules, wire_schemas, function)
                .map_err(|e| format!("{method} {path} request: {e}"))?;
            let responses = responses::derive(source, &modules, &handler, &method)
                .map_err(|e| format!("{method} {path} response: {e}"))?;
            let response_schemas = responses::typed(source, &handler, wire_schemas)
                .map_err(|e| format!("{method} {path} response: {e}"))?;
            result.push(Operation {
                name: tool_name(&method, path),
                method,
                path: path.to_string(),
                role: role.to_string(),
                summary,
                params: requests::parameters(source, function, &path_params(path))?,
                request,
                responses,
                response_schemas,
                surface: errors::derive(source, &handler),
            });
        }
    }
    result.sort_by(|a, b| (&a.path, &a.method).cmp(&(&b.path, &b.method)));
    Ok(result)
}

struct Registration<'a> {
    method: String,
    path: &'a str,
    handler: String,
    function: &'a ItemFn,
    role: &'static str,
    docs: String,
}

fn registrations<'a>(parsed: &'a Source<'_>) -> Result<Vec<Registration<'a>>, String> {
    let mut result = Vec::new();
    let mut seen = BTreeSet::new();
    for route in routes(parsed.text) {
        let handlers = method_handlers(route.handlers)?;
        if handlers.keys().cloned().collect::<BTreeSet<_>>() != verbs_in(route.handlers) {
            return Err(format!(
                "unsupported method registration for {}",
                route.path
            ));
        }
        for (method, handler) in handlers {
            if !seen.insert((route.path, method.clone())) {
                return Err(format!("duplicate {method} {}", route.path));
            }
            let function = parsed
                .functions
                .get(&handler)
                .ok_or_else(|| format!("missing handler {handler}"))?;
            let docs = doc_text(&function.attrs);
            // The internal namespace is the per-attempt credential channel, not
            // a role mintable on a tenant API key. Other routes require role docs.
            let internal = route.path.starts_with("/v1/internal/");
            let role = if internal {
                "attempt"
            } else {
                role_of(&docs).ok_or_else(|| format!("missing role on {handler}"))?
            };
            result.push(Registration {
                method,
                path: route.path,
                handler,
                function,
                role,
                docs,
            });
        }
    }
    Ok(result)
}

/// Whether the public OpenAPI contract publishes a registered operation.
#[must_use]
pub fn is_public_operation(path: &str, role: &str) -> bool {
    (matches!(path, "/healthz" | "/readyz") || path.starts_with("/v1/"))
        && !path.starts_with("/v1/internal/")
        && matches!(role, "viewer" | "steward" | "admin" | "public")
}

/// Method and route-template pairs for the customer listener. Readiness and
/// liveness share the same public declarations as the customer operations.
///
/// # Errors
/// Returns an error for a missing role, unresolved handler or ambiguous registration.
pub fn public_operations(source: &str) -> Result<BTreeSet<(String, String)>, String> {
    let parsed = Source::parse(source)?;
    Ok(registrations(&parsed)?
        .into_iter()
        .filter(|op| is_public_operation(op.path, op.role))
        .map(|op| (op.method, op.path.to_owned()))
        .collect())
}

fn doc_text(attrs: &[syn::Attribute]) -> String {
    attrs
        .iter()
        .filter_map(|attr| {
            if !attr.path().is_ident("doc") {
                return None;
            }
            let syn::Meta::NameValue(meta) = &attr.meta else {
                return None;
            };
            let syn::Expr::Lit(lit) = &meta.value else {
                return None;
            };
            let syn::Lit::Str(text) = &lit.lit else {
                return None;
            };
            Some(text.value().trim().to_string())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn method_handlers(expr: &str) -> Result<BTreeMap<String, String>, String> {
    use syn::visit::Visit;
    struct Methods(BTreeMap<String, String>);
    impl<'ast> Visit<'ast> for Methods {
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let syn::Expr::Path(path) = call.func.as_ref()
                && let Some(name) = path.path.segments.last()
            {
                self.insert(&name.ident.to_string(), call.args.first());
            }
            syn::visit::visit_expr_call(self, call);
        }
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            self.insert(&call.method.to_string(), call.args.first());
            syn::visit::visit_expr_method_call(self, call);
        }
    }
    impl Methods {
        fn insert(&mut self, method: &str, arg: Option<&syn::Expr>) {
            if !matches!(
                method,
                "get"
                    | "post"
                    | "put"
                    | "patch"
                    | "delete"
                    | "head"
                    | "options"
                    | "trace"
                    | "connect"
            ) {
                return;
            }
            if let Some(syn::Expr::Path(path)) = arg
                && let Some(ident) = path.path.get_ident()
            {
                self.0.insert(method.to_uppercase(), ident.to_string());
            }
        }
    }
    let expr: syn::Expr = syn::parse_str(expr.trim().trim_matches(',').trim())
        .map_err(|e| format!("parse route handlers: {e}"))?;
    let mut methods = Methods(BTreeMap::new());
    methods.visit_expr(&expr);
    if methods.0.is_empty() {
        return Err("route has no supported handler".into());
    }
    Ok(methods.0)
}
