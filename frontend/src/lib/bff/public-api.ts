import "server-only";

import { createHash, timingSafeEqual } from "node:crypto";

import publicDoc from "@/lib/api/openapi.public.json";
import { env } from "@/lib/env";
import { withRequestContext } from "@/lib/telemetry/context";
import { TRACEPARENT_HEADER, resolveTraceparent } from "@/lib/telemetry/traceparent";
import { upstreamFetch } from "./upstream";

/**
 * The public API's door (#1527): `https://api.dupezero.com/v1/…`, served by
 * this app and forwarded to the cluster-internal er-server.
 *
 * The owner chose this over routing the load balancer to er-server directly
 * (2026-12-03): er-server stays on no load balancer (infrastructure §4.1), and
 * the hostname customers code against can move to a direct route later without
 * changing. So this module is the only thing between the internet and the
 * control plane for an API call, and it is written as an allowlist:
 *
 * - **Only operations in the public contract.** The method and path must match
 *   an operation in `openapi.public.json`, which er-server generates with every
 *   operator-only route and every `/v1/internal` attempt route left out. Any
 *   other request is a 404 here and never reaches er-server, whatever
 *   credential it carries.
 * - **Only the caller's own key.** The `Authorization` header is forwarded as
 *   sent; this app's operator token is never attached, and a request
 *   presenting it is refused — the public door must not be a way to use the
 *   platform's own credential even by someone who obtained it. The refusal is
 *   er-server's own answer to a bad key, compared in constant time, so the
 *   door is not an oracle that confirms a guessed operator token.
 * - **Nothing from a browser session.** No cookie, no `x-acting-user`: the key
 *   is the identity, and er-server records it as such.
 *
 * Errors keep er-server's own shape, `{ "detail": … }`, because that is the
 * public contract; the BFF's `{ code, message }` envelope is this app's
 * private language with its own browser.
 */

const METHODS = ["get", "post", "put", "patch", "delete"] as const;
type Method = Uppercase<(typeof METHODS)[number]>;

interface Operation {
  method: Method;
  template: string;
  pattern: RegExp;
}

/** `/v1/orgs/{org}/usage` → a matcher for exactly one segment per parameter. */
function matcher(template: string): RegExp {
  const escaped = template
    .split(/\{[^}]+\}/)
    .map((part) => part.replace(/[.*+?^$()|[\]\\]/g, "\\$&"));
  return new RegExp(`^${escaped.join("[^/]+")}$`);
}

const OPERATIONS: readonly Operation[] = Object.entries(
  (publicDoc as { paths: Record<string, Record<string, unknown>> }).paths,
).flatMap(([template, item]) =>
  template.startsWith("/v1/")
    ? METHODS.filter((method) => method in item).map((method) => ({
        method: method.toUpperCase() as Method,
        template,
        pattern: matcher(template),
      }))
    : [],
);

/**
 * The public operation a request names, or `null`. The path is matched as it
 * arrived (still percent-encoded), so an encoded `/` in a value stays inside
 * its segment rather than opening a path the contract does not list.
 */
export function publicOperation(method: string, path: string): Operation | null {
  if (path.includes("/../") || path.endsWith("/..") || path.includes("/./")) return null;
  return OPERATIONS.find((op) => op.method === method && op.pattern.test(path)) ?? null;
}

/** How many operations the door serves: reported by tests, so a document that
 * stopped parsing reads as a suspicious zero rather than a door that is shut. */
export const PUBLIC_OPERATION_COUNT = OPERATIONS.length;

/** The response headers a client of the API can use; everything else stays. */
const RESPONSE_HEADERS = [
  "content-type",
  "content-disposition",
  "idempotent-replayed",
  "retry-after",
  "x-er-snapshot",
  "x-er-next-cursor",
] as const;

function problem(status: number, detail: string): Response {
  return Response.json({ detail }, { status, headers: { "cache-control": "no-store" } });
}

const BEARER = /^Bearer \S+$/;

/**
 * The public operations that spend a model call on the caller's behalf
 * (#1618). er-server holds no bring-your-own key: an org that brought one has
 * it sealed in this app, and these operations are handed it for the request
 * (`x-er-ai-key`), exactly as the app's own screens hand it over. An org on the
 * deployment's key is unaffected — er-server ignores the header for it.
 */
export const AI_OPERATIONS: ReadonlySet<string> = new Set([
  "/v1/orgs/{org}/datasets/{ds}/source-analysis",
  "/v1/orgs/{org}/datasets/{ds}/survivorship/suggest",
  "/v1/orgs/{org}/datasets/{ds}/reviews/{review_id}/recommend",
  "/v1/orgs/{org}/datasets/{ds}/config/explain",
  "/v1/orgs/{org}/datasets/{ds}/config/draft",
  "/v1/orgs/{org}/datasets/{ds}/config/starter",
  "/v1/orgs/{org}/datasets/{ds}/profile/explain",
  "/v1/orgs/{org}/datasets/{ds}/golden-records/{entity_id}/enrich",
]);

/** The org's own key for an AI operation, or nothing. A lookup that fails is
 * nothing too: er-server then answers with its documented "no key" refusal,
 * which is the truth, rather than this door answering 500. */
async function ownKeyFor(pathname: string): Promise<string | undefined> {
  const org = decodeURIComponent(pathname.split("/")[3] ?? "");
  if (org === "") return undefined;
  try {
    const { sealedOrgKey } = await import("@/lib/ai/config");
    return (await sealedOrgKey(org)) ?? undefined;
  } catch (error) {
    console.error("public-api: the org's own model key could not be read", error);
    return undefined;
  }
}

/** er-server's answer to a credential it does not accept, word for word. */
const INVALID_CREDENTIAL = "invalid credential";

/**
 * Whether `authorization` carries this app's operator token. Both sides are
 * hashed first so the comparison is constant-time and length-independent;
 * `timingSafeEqual` on the raw strings would throw on a length mismatch, which
 * is itself a timing signal.
 */
function isOperatorCredential(authorization: string): boolean {
  const digest = (value: string) => createHash("sha256").update(value).digest();
  return timingSafeEqual(digest(authorization), digest(`Bearer ${env().ERSERVER_OPERATOR_TOKEN}`));
}

/** Forward one public API call, or refuse it. Never throws. */
export async function forwardPublicApi(request: Request): Promise<Response> {
  const url = new URL(request.url);
  const method = request.method.toUpperCase();
  const operation = publicOperation(method, url.pathname);
  if (!operation) {
    return problem(404, `no ${method} ${url.pathname} in the public API`);
  }
  const authorization = request.headers.get("authorization")?.trim() ?? "";
  if (!BEARER.test(authorization)) {
    return problem(401, "an API key is required: send Authorization: Bearer <key>");
  }
  if (isOperatorCredential(authorization)) return problem(401, INVALID_CREDENTIAL);

  // The proxy already established a validated trace context; carry it, so an
  // API call is one trace from the edge to the SQL it runs.
  const aiKey = AI_OPERATIONS.has(operation.template) ? await ownKeyFor(url.pathname) : undefined;
  const context = resolveTraceparent(request.headers.get(TRACEPARENT_HEADER));
  return withRequestContext(context, async () => {
    let upstream: Response;
    try {
      upstream = await upstreamFetch({
        path: url.pathname,
        authorization,
        method,
        searchParams: url.searchParams,
        body: method === "GET" || method === "DELETE" ? undefined : (request.body ?? undefined),
        contentType: request.headers.get("content-type") ?? undefined,
        idempotencyKey: request.headers.get("idempotency-key") ?? undefined,
        aiKey,
      });
    } catch (error) {
      console.error("public-api: upstream unreachable", error);
      return problem(502, "the API is unavailable; retry shortly");
    }
    const headers = new Headers({ "cache-control": "no-store" });
    for (const name of RESPONSE_HEADERS) {
      const value = upstream.headers.get(name);
      if (value !== null) headers.set(name, value);
    }
    return new Response(upstream.body, { status: upstream.status, headers });
  });
}
