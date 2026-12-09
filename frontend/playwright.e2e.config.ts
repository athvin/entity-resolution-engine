import { defineConfig, devices } from "@playwright/test";

/**
 * The full-stack tier ("actually works end to end"): Playwright against the real
 * seeded stack — the er-platform chart in a local kind cluster, so jobs really
 * run (#1761). Gated on FRONTEND_E2E=1 (mirrors the server's ERSERVER_E2E
 * convention) and never runs on the PR path — `make frontend-e2e` is the
 * documented release gate, and it stands the cluster up, seeds it and sets the
 * environment this file reads (scripts/frontend-dev/fullstack-kind.sh).
 *
 * No visual comparison here (pixels depend on live data); every journey step
 * saves a full-page screenshot via the snap() helper instead.
 */
const artifactsDir = process.env.PLAYWRIGHT_ARTIFACTS_DIR;

export default defineConfig({
  testDir: "./tests/e2e",
  globalSetup: "./tests/e2e/global-setup.ts",
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 300_000,
  ignoreSnapshots: true,
  outputDir: artifactsDir ? `${artifactsDir}/e2e-results` : "./test-results",
  reporter: [
    ["list"],
    [
      "html",
      {
        outputFolder: artifactsDir ? `${artifactsDir}/e2e-report` : "./playwright-report",
        open: "never",
      },
    ],
  ],
  use: {
    baseURL: "http://localhost:3200",
    trace: "on-first-retry",
    video: "retain-on-failure",
    screenshot: "only-on-failure",
  },
  projects: [
    {
      name: "desktop-chromium",
      use: { ...devices["Desktop Chrome"], viewport: { width: 1440, height: 900 } },
    },
    { name: "mobile-chrome", use: { ...devices["Pixel 7"] } },
  ],
  webServer: [
    // The mock Google IdP (#1399), alone, because er-server here is the real
    // one (#1619). A founder's journey starts at Google sign-in.
    // fullstack-kind.sh refuses to start when :8030 is already held, for the
    // same reason it refuses :3200: `reuseExistingServer` would adopt it.
    {
      command: process.env.ER_FULLSTACK_IDP_CONTEXT
        ? 'kubectl --context "$ER_FULLSTACK_IDP_CONTEXT" -n "$ER_FULLSTACK_IDP_NAMESPACE" port-forward deployment/web-api-blue 8030:8030'
        : "node tests/e2e/mock-idp.mjs",
      port: 8030,
      reuseExistingServer: true,
      env: { MOCK_IDP_PORT: "8030" },
    },
    {
      command: "node_modules/.bin/next start --port 3200",
      port: 3200,
      reuseExistingServer: true,
      env: {
        // fullstack-kind.sh points this at the kind cluster's er-api.
        ERSERVER_BASE_URL: process.env.ERSERVER_BASE_URL ?? "http://localhost:8000",
        ERSERVER_OPERATOR_TOKEN: process.env.ERSERVER_OPERATOR_TOKEN ?? "dev-operator-token",
        ERWEB_DATABASE_URL:
          process.env.ERWEB_DATABASE_URL ?? "postgresql://postgres:er@localhost:5433/postgres",
        ERWEB_SESSION_SECRET:
          process.env.ERWEB_SESSION_SECRET ?? "dev-session-secret-dev-session-secret",
        ERWEB_CREDENTIAL_KEY:
          process.env.ERWEB_CREDENTIAL_KEY ?? "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=",
        ERWEB_INSECURE_COOKIES: "1", // plain-HTTP localhost
        // Google sign-in against the mock IdP above, and self-serve signup on
        // (#1619): the founder path signs in, founds a workspace at /welcome, and
        // the BFF provisions it on the real er-server through the cluster's
        // ER_PROVISION_* profile (values-kind-fullstack.yaml). The origin is what
        // the redirect URI is built from, so it is the address the browser uses.
        // These are runtime settings, read when the server starts; `pnpm build`
        // never sees them.
        ERWEB_PUBLIC_BASE_URL: "http://localhost:3200",
        ERWEB_GOOGLE_SSO_ENABLED: "1",
        ERWEB_OIDC_GOOGLE_ISSUER: "http://localhost:8030/oidc",
        ERWEB_OIDC_GOOGLE_CLIENT_ID: "mock-google-client",
        ERWEB_OIDC_GOOGLE_CLIENT_SECRET: "mock-google-secret",
        ERWEB_SELF_SERVE_SIGNUP_ENABLED: "1",
      },
    },
  ],
});
