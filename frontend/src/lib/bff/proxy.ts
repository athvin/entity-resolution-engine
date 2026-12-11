import "server-only";
import { NextResponse } from "next/server";

import { identityFromCookies, type Identity, type Membership } from "@/lib/auth/session";
import { ROLE_RANK } from "@/lib/domain/roles";
import { allowsAnalytics } from "@/lib/site/privacy-choices";
import type { HttpMethod, UpstreamResponse } from "@/lib/api/contract";
import type { BffError, BffErrorCode } from "./errors";
import { upstreamFetch } from "./upstream";

/**
 * The heart of the BFF: session → effective identity → credential → typed
 * fetch to erserver → the shared error envelope. Route handlers stay thin.
 */

/**
 * The shape erserver mints an org name in — enforced on the provisioning path by
 * `api/admin/orgs` and re-exported from here so the READ paths share one
 * definition.
 */
export const ORG_SLUG = /^[a-z0-9][a-z0-9_-]*$/;

/** Longest org name the provisioning schema accepts. */
const ORG_MAX_LENGTH = 128;

/**
 * Reject an org name that is not a slug, before it reaches a URL.
 *
 * Every other path parameter is `encodeURIComponent`-ed at its call site; `org`
 * never was, at any of the ~46 tenant routes that interpolate it into
 * `/v1/orgs/${org}/…`. `new URL()` resolves `..` segments, so a name containing
 * them re-points the upstream request at a different path — with the BFF's
 * privileged credential attached.
 *
 * Membership lookup already made that unreachable for tenant users: a name that
 * matches no membership 404s. The gap was the super-admin branch below, which
 * returns access for ANY string. A super admin can already reach every org, so
 * this is not privilege escalation — but it kept a traversal primitive alive
 * behind the operator token, and it meant the audit trail could record a request
 * for an org that does not exist. Both are cheap to close here, once, rather
 * than at 46 call sites.
 *
 * Exported because the four `api/admin/orgs/[org]/…` routes do NOT come through
 * requireOrgAccess — they authorize with requireSuperAdmin and call
 * `operatorFetch` with the same raw interpolation — so they call this directly.
 * operatorFetch cannot do it for them: it receives a whole path and has no way
 * to know which segment was an org name.
 */
export function requireOrgSlug(org: string): void {
  if (org.length > ORG_MAX_LENGTH || !ORG_SLUG.test(org)) {
    // 404, not 422: the same answer a non-member gets, so a malformed probe
    // learns no more than an unauthorized one.
    throw new BffFailure(404, "not_found", "not found");
  }
}

/**
 * The shape a dataset name is minted in — the same slug grammar as an org,
 * because a dataset name is a URL path segment interpolated into
 * `/v1/orgs/${org}/datasets/${ds}/…` exactly the way an org name is.
 */
export const DATASET_SLUG = ORG_SLUG;

/** Longest dataset name the provisioning schema accepts. */
const DATASET_MAX_LENGTH = 128;

/**
 * Reject a dataset name that is not a slug, before it reaches a URL — the
 * dataset twin of [`requireOrgSlug`], for the same traversal reason: the
 * segment is raw-interpolated with the BFF's privileged credential attached.
 * 404 (not 422) so a malformed probe learns no more than an unauthorized one.
 */
export function requireDatasetSlug(dataset: string): void {
  if (dataset.length > DATASET_MAX_LENGTH || !DATASET_SLUG.test(dataset)) {
    throw new BffFailure(404, "not_found", "not found");
  }
}

export class BffFailure extends Error {
  readonly body: BffError;
  readonly status: number;
  /** The control plane's own status, when this failure maps one. Lets a route
   * tell an upstream 501 ("this deployment has no such store") from a fault
   * without sniffing the detail text — see `forwardUnlessNotImplemented`. */
  upstream?: number;

  constructor(status: number, code: BffErrorCode, message: string, extra?: Partial<BffError>) {
    super(message);
    this.status = status;
    this.body = { code, message, ...extra };
  }

  response(): NextResponse {
    return NextResponse.json(this.body, { status: this.status });
  }
}

export async function requireIdentity(): Promise<Identity> {
  const identity = await identityFromCookies();
  if (!identity) throw new BffFailure(401, "unauthorized", "sign in to continue");
  return identity;
}

export interface EffectiveOrgAccess {
  identity: Identity;
  org: string;
  role: Membership["role"];
  /** True when acting through the operator token (super admin without membership). */
  viaOperator: boolean;
}

/** Resolve what the acting user may do inside `org`. */
export async function requireOrgAccess(
  org: string,
  minimum: Membership["role"],
): Promise<EffectiveOrgAccess> {
  // Identity first, so a stale session still gets 401 rather than having a
  // malformed org name answer 404 and hide that the session expired.
  const identity = await requireIdentity();
  requireOrgSlug(org);

  // An active impersonation REPLACES the super admin's powers entirely: the
  // impersonated role is enforced with the org's real stored key, and every
  // other org answers 404 — "view as tenant" means seeing exactly what they see.
  if (identity.impersonating && identity.user.isSuperAdmin) {
    if (identity.impersonating.org !== org) {
      throw new BffFailure(404, "not_found", "not found");
    }
    if (ROLE_RANK[identity.impersonating.role] < ROLE_RANK[minimum]) {
      throw new BffFailure(403, "forbidden", `requires the ${minimum} role in ${org}`);
    }
    return { identity, org, role: identity.impersonating.role, viaOperator: false };
  }

  const membership = identity.memberships.find((m) => m.org === org);
  if (membership) {
    if (ROLE_RANK[membership.role] < ROLE_RANK[minimum]) {
      throw new BffFailure(403, "forbidden", `requires the ${minimum} role in ${org}`);
    }
    return { identity, org, role: membership.role, viaOperator: false };
  }
  if (identity.user.isSuperAdmin) {
    return { identity, org, role: "admin", viaOperator: true };
  }
  // Non-members learn nothing about which orgs exist.
  throw new BffFailure(404, "not_found", "not found");
}

/** [`EffectiveOrgAccess`] narrowed to one dataset. Authorization is still the
 * org membership — a dataset adds scoping, not a second permission system. */
export interface EffectiveDatasetAccess extends EffectiveOrgAccess {
  dataset: string;
}

/**
 * Resolve what the acting user may do inside `org`, scoped to `dataset`.
 *
 * Deliberately nothing more than [`requireOrgAccess`] plus the dataset slug
 * check: whether the dataset exists is erserver's answer (404 from the
 * upstream), not a second lookup here. Handlers under
 * `api/orgs/[org]/datasets/[ds]/…` call this instead of requireOrgAccess and
 * build upstream paths with [`datasetPath`].
 */
export async function requireDatasetAccess(
  org: string,
  dataset: string,
  minimum: Membership["role"],
): Promise<EffectiveDatasetAccess> {
  const access = await requireOrgAccess(org, minimum);
  requireDatasetSlug(dataset);
  return { ...access, dataset };
}

/** The one audited place a dataset-scoped upstream path is built:
 * `/v1/orgs/<org>/datasets/<ds><suffix>`. Both segments were slug-checked when
 * the access value was minted, so the interpolation cannot traverse. */
export function datasetPath<S extends string>(
  access: EffectiveDatasetAccess,
  suffix: S,
): `/v1/orgs/${string}/datasets/${string}${S}` {
  return `/v1/orgs/${access.org}/datasets/${access.dataset}${suffix}`;
}

/** The three ways erserver says 409: a held writer lock, a dataset that is not
 * active, or an org that is not active — told apart by the detail text, which
 * is the only channel the status carries. */
function conflictCode(detail: string): BffErrorCode {
  if (detail.includes("writer lock")) return "writer_locked";
  if (detail.includes("dataset")) return "dataset_not_active";
  return "org_not_active";
}

function mapUpstreamError(status: number, detail: string): BffFailure {
  const table: Record<number, [BffErrorCode, number]> = {
    401: ["internal", 502], // our stored credential was rejected — a BFF fault, not the user's
    403: ["forbidden", 403],
    404: ["not_found", 404],
    // The org's record allowance and its soft buffer are used. A customer
    // state with its own remedy (raise the allowance), never a BFF fault: it
    // used to fall through to 502 "internal" (#1522).
    402: ["allowance_reached", 402],
    409: [conflictCode(detail), 409],
    413: ["payload_too_large", 413],
    422: ["validation", 422],
    503: ["lake_unavailable", 503],
  };
  const [code, ours] = table[status] ?? ["internal", 502];
  return new BffFailure(ours, code, detail || `upstream returned ${String(status)}`);
}

export interface ForwardOptions<M extends HttpMethod = HttpMethod> {
  method?: M;
  /** Minimum erserver role the call needs; also selects the stored key. */
  role?: Membership["role"];
  searchParams?: URLSearchParams;
  body?: unknown;
  streamBody?: { body: ReadableStream<Uint8Array>; contentType: string };
  idempotencyKey?: string;
  /** An org's own model key for an er-server AI route (`UpstreamCall.aiKey`). */
  aiKey?: string | undefined;
}

/** Call erserver as the effective identity; returns the raw `Response` once the
 * status is known to be OK. Shared by `forward` (JSON) and `forwardStream`
 * (binary pass-through) so auth, credential selection and error mapping live in
 * one place. On a non-OK status the upstream `detail` is mapped to a BffFailure. */
async function rawFetch(
  access: EffectiveOrgAccess,
  path: string,
  options: ForwardOptions,
): Promise<Response> {
  const role = options.role ?? "viewer";
  if (ROLE_RANK[access.role] < ROLE_RANK[role]) {
    throw new BffFailure(403, "forbidden", `requires the ${role} role in ${access.org}`);
  }
  const { credentialForAccess } = await import("./credentials");
  const bearer = await credentialForAccess(access, role);

  let response: Response;
  try {
    response = await upstreamFetch({
      path,
      authorization: `Bearer ${bearer}`,
      method: options.method,
      searchParams: options.searchParams,
      json: options.body,
      body: options.streamBody?.body,
      contentType: options.streamBody?.contentType,
      idempotencyKey: options.idempotencyKey,
      actingUser: access.identity.user.email,
      aiKey: options.aiKey,
    });
  } catch {
    throw new BffFailure(502, "internal", "the control plane is unreachable");
  }
  if (!response.ok) {
    let detail = "";
    try {
      const parsed: unknown = await response.json();
      if (typeof parsed === "object" && parsed !== null && "detail" in parsed) {
        detail = String(parsed.detail);
      }
    } catch {
      // non-JSON upstream error body; the status is enough
    }
    const failure = mapUpstreamError(response.status, detail);
    failure.upstream = response.status;
    throw failure;
  }
  const method = options.method ?? "GET";
  if (method !== "GET" && access.identity.impersonating) {
    // Dual-identity trail: erserver's audit_log records "user:<email> via key:…";
    // this row records that the person was a super admin acting as the tenant.
    const { writeAudit } = await import("./audit");
    await writeAudit(access.identity, "impersonated.mutation", { method, path }, access.org);
  }
  return response;
}

/** Call erserver as the effective identity; returns the parsed JSON body. */
export async function forward<P extends string, M extends HttpMethod = "get">(
  access: EffectiveOrgAccess,
  path: P,
  options: ForwardOptions<M> = {},
): Promise<UpstreamResponse<P, Lowercase<M>>> {
  const response = await rawFetch(access, path, options);
  return (await response.json()) as UpstreamResponse<P, Lowercase<M>>;
}

/** `forward`, except that an upstream **501** — er-server booted without the
 * store this read needs, such as a Postgres-less server asked for tags — is
 * `null` rather than a failure (#896).
 *
 * For an optional column of a larger answer, never for the answer itself: a
 * caller that cannot do without the value must use `forward`, so a lost DSN
 * stays loud everywhere it matters. Every other status maps exactly as
 * `forward` maps it.
 */
export async function forwardUnlessNotImplemented<P extends string, M extends HttpMethod = "get">(
  access: EffectiveOrgAccess,
  path: P,
  options: ForwardOptions<M> = {},
): Promise<UpstreamResponse<P, Lowercase<M>> | null> {
  try {
    return await forward(access, path, options);
  } catch (error) {
    if (error instanceof BffFailure && error.upstream === 501) return null;
    throw error;
  }
}

/** An Arrow data-lane pass-through: the upstream body as a byte stream plus the
 * content type and the snapshot / next-cursor headers the read API carries. */
export interface StreamResponse {
  body: ReadableStream<Uint8Array> | null;
  contentType: string;
  snapshot: string | null;
  nextCursor: string | null;
}

/** Call erserver and pass its body through untouched (no JSON decode) — for the
 * binary Arrow-IPC data lane. The route re-emits `body` with the preserved
 * headers so the browser decodes the stream in place. */
export async function forwardStream(
  access: EffectiveOrgAccess,
  path: string,
  options: ForwardOptions = {},
): Promise<StreamResponse> {
  const response = await rawFetch(access, path, options);
  return {
    body: response.body,
    contentType: response.headers.get("content-type") ?? "application/vnd.apache.arrow.stream",
    snapshot: response.headers.get("x-er-snapshot"),
    nextCursor: response.headers.get("x-er-next-cursor"),
  };
}

/**
 * Wrap a route handler body so every BffFailure becomes its envelope response —
 * and so the request's trace context is visible to everything it awaits.
 *
 * The signature is deliberately unchanged. ~101 handler files call this, and
 * threading a context argument through all of them (and through every function
 * between them and `upstreamFetch`) would mean a handler that forgot loses the
 * trace with no error. `withRequestContext` puts it in an `AsyncLocalStorage`
 * instead, so no route file changes and a handler that bypasses `respond()`
 * degrades to a fresh trace rather than to none.
 *
 * `headers()` is read HERE rather than in `upstreamFetch` because it is a
 * Request-time API: calling it opts its caller into dynamic rendering, and
 * `forward` is reachable from a server component. A route handler is already
 * dynamic, so reading it at this boundary costs nothing.
 */
export async function respond(run: () => Promise<NextResponse>): Promise<NextResponse> {
  const { headers } = await import("next/headers");
  const { withRequestContext } = await import("@/lib/telemetry/context");
  const { TRACEPARENT_HEADER, resolveTraceparent } = await import("@/lib/telemetry/traceparent");

  // The proxy already put a validated context on the request. Resolving again
  // is not redundant: a handler reachable without passing the proxy matcher
  // would otherwise have none, and minting here is cheaper than a trace that
  // silently stops.
  const requestHeaders = await headers();
  const incoming = requestHeaders.get(TRACEPARENT_HEADER);
  const resolved = resolveTraceparent(incoming);

  // The action is validated against the vocabulary HERE rather than forwarded
  // blind. The browser is not trusted, and an unrecognised value would either
  // be a typo the er-actions gate should have caught or something hostile; in
  // both cases dropping it is right, because an action name reaches a span
  // store and a dashboard dimension.
  const { ACTION_HEADER, isUiAction } = await import("@/lib/telemetry/actions");
  const claimed = requestHeaders.get(ACTION_HEADER);
  const context =
    claimed !== null && isUiAction(claimed) && allowsAnalytics(requestHeaders.get("cookie") ?? "")
      ? { ...resolved, action: claimed }
      : resolved;

  return withRequestContext(context, async () => {
    try {
      return await run();
    } catch (error) {
      if (error instanceof BffFailure) return error.response();
      console.error("bff: unhandled failure", error);
      return new BffFailure(500, "internal", "internal error").response();
    }
  });
}
