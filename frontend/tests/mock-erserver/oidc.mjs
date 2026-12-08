/**
 * A small OpenID Connect provider standing in for Google (#1399).
 *
 * Mounted by the mock er-server under `/oidc`, so its issuer is
 * `http://localhost:<port>/oidc` and no extra port is needed. Playwright points
 * the app at it with ERWEB_OIDC_GOOGLE_ISSUER; every later ticket in the
 * sign-in epic tests through it.
 *
 * It is a real provider in the parts the app checks, so a test passing here
 * means the app enforced the property, not that the mock skipped it:
 *
 * - discovery, authorize, token and JWKS endpoints with the metadata
 *   openid-client validates (the issuer must match exactly);
 * - the authorization code is single-use, bound to its client, redirect URI
 *   and PKCE challenge, and refused (`invalid_grant`) otherwise;
 * - the ID token is RS256-signed with a key published at the JWKS endpoint.
 *
 * WHO signs in is chosen by the test, per browser context: a `mock_oidc` cookie
 * on localhost holding base64url JSON — `{sub, email, email_verified, hd, name}`
 * plus tamper knobs for the negative cases (`aud`, `iss`, `nonce`,
 * `exp_offset`, `state`, `cancel`). A cookie rather than server state because
 * the device projects share this one server; a context's cookies are its own.
 * No cookie means the person cancelled at the account chooser.
 */
import { createHash, generateKeyPairSync, randomBytes, sign } from "node:crypto";

export const MOCK_CLIENT_ID = "mock-google-client";
export const MOCK_CLIENT_SECRET = "mock-google-secret";
/**
 * A second registered client, for the registry's fake second provider
 * (#1843, `tests/unit/sso-registry.test.ts`): the same issuer serving a client
 * whose only redirect URI is that provider's callback, so the test proves the
 * redirect URI, `aud` and client authentication are each provider's own.
 */
export const MOCK_SECOND_CLIENT_ID = "mock-second-client";
export const MOCK_SECOND_CLIENT_SECRET = "mock-second-secret";
/**
 * Each client's secret and the callbacks it has registered, as a Google
 * client lists its authorized redirect URIs: the functional tier's app
 * (:3100) and the full-stack tier's (:3200), which serves this provider from
 * `tests/e2e/mock-idp.mjs` (#1619). Anything else is `redirect_uri_mismatch`.
 */
const CLIENTS = new Map([
  [
    MOCK_CLIENT_ID,
    {
      secret: MOCK_CLIENT_SECRET,
      redirectUris: new Set([
        "http://localhost:3100/api/auth/sso/google/callback",
        "http://localhost:3200/api/auth/sso/google/callback",
      ]),
    },
  ],
  [
    MOCK_SECOND_CLIENT_ID,
    {
      secret: MOCK_SECOND_CLIENT_SECRET,
      redirectUris: new Set(["http://localhost:3100/api/auth/sso/acme/callback"]),
    },
  ],
]);
const CODE_TTL_MS = 60_000;

const { privateKey, publicKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
const KID = randomBytes(8).toString("hex");
const JWK = { ...publicKey.export({ format: "jwk" }), kid: KID, alg: "RS256", use: "sig" };

/** code -> what it was issued for */
const codes = new Map();

const b64url = (value) => Buffer.from(value).toString("base64url");

function jwt(payload) {
  const head = b64url(JSON.stringify({ alg: "RS256", typ: "JWT", kid: KID }));
  const body = b64url(JSON.stringify(payload));
  const signature = sign("sha256", Buffer.from(`${head}.${body}`), privateKey).toString(
    "base64url",
  );
  return `${head}.${body}.${signature}`;
}

function cookie(req, name) {
  for (const part of (req.headers.cookie ?? "").split(";")) {
    const [key, ...rest] = part.trim().split("=");
    if (key === name) return rest.join("=");
  }
  return undefined;
}

function json(res, status, body) {
  res.writeHead(status, { "content-type": "application/json", "cache-control": "no-store" });
  res.end(JSON.stringify(body));
}

function redirect(res, location) {
  res.writeHead(302, { location: location.toString() });
  res.end();
}

async function form(req) {
  const chunks = [];
  for await (const chunk of req) chunks.push(chunk);
  return new URLSearchParams(Buffer.concat(chunks).toString("utf8"));
}

/** Client authentication: client_secret_post or client_secret_basic. */
function clientOf(req, body) {
  const basic = req.headers.authorization?.match(/^Basic (.+)$/);
  if (basic) {
    const [id, secret] = Buffer.from(basic[1], "base64")
      .toString("utf8")
      .split(":")
      .map((part) => decodeURIComponent(part));
    return { id, secret };
  }
  return { id: body.get("client_id"), secret: body.get("client_secret") };
}

/**
 * Handle `/oidc/*`. Returns true when it answered.
 * @param {import("node:http").IncomingMessage} req
 * @param {import("node:http").ServerResponse} res
 * @param {URL} url
 * @param {number} port
 */
export async function handleOidc(req, res, url, port) {
  const issuer = `http://localhost:${String(port)}/oidc`;
  const path = url.pathname;

  if (path === "/oidc/.well-known/openid-configuration") {
    json(res, 200, {
      issuer,
      authorization_endpoint: `${issuer}/authorize`,
      token_endpoint: `${issuer}/token`,
      jwks_uri: `${issuer}/jwks`,
      response_types_supported: ["code"],
      subject_types_supported: ["public"],
      id_token_signing_alg_values_supported: ["RS256"],
      scopes_supported: ["openid", "email", "profile"],
      token_endpoint_auth_methods_supported: ["client_secret_post", "client_secret_basic"],
      code_challenge_methods_supported: ["S256"],
      claims_supported: ["sub", "email", "email_verified", "hd", "name", "iss", "aud"],
    });
    return true;
  }

  if (path === "/oidc/jwks") {
    json(res, 200, { keys: [JWK] });
    return true;
  }

  if (path === "/oidc/authorize" && req.method === "GET") {
    const q = url.searchParams;
    const redirectUri = q.get("redirect_uri") ?? "";
    // Google shows its own error page for these and never redirects; so does this.
    const registered = CLIENTS.get(q.get("client_id") ?? "");
    if (!registered || !registered.redirectUris.has(redirectUri)) {
      json(res, 400, { error: "redirect_uri_mismatch" });
      return true;
    }
    if (q.get("response_type") !== "code" || q.get("code_challenge_method") !== "S256") {
      json(res, 400, { error: "invalid_request" });
      return true;
    }
    const back = new URL(redirectUri);
    const raw = cookie(req, "mock_oidc");
    let chosen;
    try {
      chosen = raw ? JSON.parse(Buffer.from(raw, "base64url").toString("utf8")) : null;
    } catch {
      chosen = null;
    }
    if (!chosen || chosen.cancel) {
      back.searchParams.set("error", "access_denied");
      back.searchParams.set("state", q.get("state") ?? "");
      redirect(res, back);
      return true;
    }
    const code = randomBytes(24).toString("base64url");
    codes.set(code, {
      clientId: q.get("client_id"),
      chosen,
      nonce: q.get("nonce"),
      challenge: q.get("code_challenge"),
      redirectUri,
      expires: Date.now() + CODE_TTL_MS,
    });
    back.searchParams.set("code", code);
    back.searchParams.set("state", chosen.state ?? q.get("state") ?? "");
    redirect(res, back);
    return true;
  }

  if (path === "/oidc/token" && req.method === "POST") {
    const body = await form(req);
    const client = clientOf(req, body);
    if (CLIENTS.get(client.id ?? "")?.secret !== client.secret) {
      json(res, 401, { error: "invalid_client" });
      return true;
    }
    const issued = codes.get(body.get("code") ?? "");
    // Single use: removed whether or not the rest of the request is valid.
    codes.delete(body.get("code") ?? "");
    const verifier = body.get("code_verifier") ?? "";
    const challenge = createHash("sha256").update(verifier).digest("base64url");
    if (
      body.get("grant_type") !== "authorization_code" ||
      !issued ||
      // A code is redeemable only by the client it was issued to.
      issued.clientId !== client.id ||
      issued.expires < Date.now() ||
      issued.redirectUri !== body.get("redirect_uri") ||
      issued.challenge !== challenge
    ) {
      json(res, 400, { error: "invalid_grant" });
      return true;
    }
    const { chosen } = issued;
    const now = Math.floor(Date.now() / 1000) + Number(chosen.exp_offset ?? 0);
    const claims = {
      iss: chosen.iss ?? issuer,
      aud: chosen.aud ?? issued.clientId,
      azp: issued.clientId,
      sub: chosen.sub,
      email: chosen.email,
      email_verified: chosen.email_verified ?? true,
      ...(chosen.hd ? { hd: chosen.hd } : {}),
      ...(chosen.name ? { name: chosen.name } : {}),
      nonce: chosen.nonce ?? issued.nonce,
      iat: now - 5,
      exp: now + 3600,
    };
    json(res, 200, {
      access_token: randomBytes(24).toString("base64url"),
      token_type: "Bearer",
      expires_in: 3600,
      scope: "openid email profile",
      id_token: jwt(claims),
    });
    return true;
  }

  return false;
}
