/**
 * The mock Google IdP (#1399) on its own, for the full-stack tier (#1619).
 *
 * The functional tier mounts `../mock-erserver/oidc.mjs` inside the mock
 * er-server. Here er-server is the real one, so the same provider is served
 * alone. It is the same code, so a founder's sign-in on this tier passes the
 * checks the functional tier's does: single-use, PKCE-bound codes, an RS256 ID
 * token, and an exact issuer. playwright.e2e.config.ts starts it beside the
 * app and points ERWEB_OIDC_GOOGLE_ISSUER at it. A test chooses who signs in
 * with the `mock_oidc` cookie (helpers.ts `chooseGoogleAccount`).
 */
import { createServer } from "node:http";

import { handleOidc } from "../mock-erserver/oidc.mjs";

const PORT = Number(process.env.MOCK_IDP_PORT ?? "8030");

const server = createServer((req, res) => {
  const url = new URL(req.url ?? "/", `http://localhost:${String(PORT)}`);
  void (async () => {
    if (url.pathname.startsWith("/oidc/") && (await handleOidc(req, res, url, PORT))) return;
    res.writeHead(404, { "content-type": "application/json" });
    res.end(JSON.stringify({ error: "not_found" }));
  })().catch((error) => {
    res.writeHead(500, { "content-type": "application/json" });
    res.end(JSON.stringify({ error: String(error) }));
  });
});

server.listen(PORT, () => {
  console.log(`mock IdP on http://localhost:${String(PORT)}/oidc`);
});
