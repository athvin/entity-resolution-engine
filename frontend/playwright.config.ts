import { createHash } from "node:crypto";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { defineConfig, devices } from "@playwright/test";

/**
 * Where the mock erserver logs the responses it sends to writes, for the
 * contract gate in `globalTeardown` to check (#1354).
 *
 * - **In the OS temp directory, not `test-results/`.** Playwright empties that
 *   after the mock has started, and the mock's next write would find no
 *   directory to append to.
 * - **Named after this checkout,** so two worktrees on one machine cannot read
 *   each other's writes.
 * - **Computed here, not imported from `tests/`.** The web image's build
 *   context leaves `tests/` out, while `next build` type-checks this file, so
 *   an import from there broke every image build (#1422).
 * - **Handed to the teardown through the environment.** The teardown runs in
 *   this process.
 */
const MOCK_WRITE_LOG = join(
  tmpdir(),
  `er-mock-writes-${createHash("sha1").update(process.cwd()).digest("hex").slice(0, 12)}.jsonl`,
);
process.env.MOCK_WRITE_LOG = MOCK_WRITE_LOG;

/**
 * The fast tier: Playwright against the mock erserver (tests/mock-erserver).
 * Carries all functional coverage, all visual baselines, and all three device
 * projects. No Docker, no real backend. The full-stack tier lives in
 * playwright.e2e.config.ts.
 *
 * Visual baselines are Linux-only (generated in CI's image or via
 * `make frontend-baselines`); on other OSes snapshot comparison is skipped so
 * local runs never fight font rendering.
 */
const artifactsDir = process.env.PLAYWRIGHT_ARTIFACTS_DIR;

/** The environment the functional tier's Next server runs with. */
const NEXT_SERVER_ENV = {
  ERSERVER_BASE_URL: "http://localhost:8010",
  ERSERVER_OPERATOR_TOKEN: "mock-operator-token",
  // PGlite: the real session/auth/vault code paths, no Docker.
  ERWEB_DATABASE_URL: "pglite://memory",
  ERWEB_TEST_FIXTURES: "1",
  ERWEB_SESSION_SECRET: "mock-session-secret-mock-session-secret",
  ERWEB_CREDENTIAL_KEY: "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=",
  ERWEB_INSECURE_COOKIES: "1", // plain-HTTP localhost
  // The scripted Anthropic endpoint: the REAL tool loop, deterministic frames.
  ANTHROPIC_API_KEY: "mock-anthropic-key",
  ANTHROPIC_BASE_URL: "http://localhost:8010/anthropic",
  // Google sign-in against the mock IdP (#1399, tests/mock-erserver/oidc.mjs).
  // The origin is what the redirect URI is built from, so it must be the
  // address the browser uses; it also makes invite links absolute here,
  // which is what production does too.
  ERWEB_PUBLIC_BASE_URL: "http://localhost:3100",
  ERWEB_GOOGLE_SSO_ENABLED: "1",
  ERWEB_OIDC_GOOGLE_ISSUER: "http://localhost:8010/oidc",
  ERWEB_OIDC_GOOGLE_CLIENT_ID: "mock-google-client",
  ERWEB_OIDC_GOOGLE_CLIENT_SECRET: "mock-google-secret",
  // The founder path (#1400): with it on, an unmatched Google account is
  // offered /welcome; the "ask your admin" branch is unit-tested.
  ERWEB_SELF_SERVE_SIGNUP_ENABLED: "1",
  // First-run tours (#1405): the engine is mounted, and with the fixtures on
  // the throwaway engine-check tour can be opened by `?tour=engine-check`.
  ERWEB_TOURS_ENABLED: "1",
  // The founder journeys found a workspace each, across three projects and
  // CI's retries; the default daily cap of 25 would refuse the later ones.
  // The cap itself is unit-tested (self-serve-signup.test.ts).
  ERWEB_SIGNUP_DAILY_CAP: "500",
};

/**
 * Locally the server is built before it starts, and that build must not see
 * NEXT_SERVER_ENV. CI builds in its own step with none of it (frontend.yml's
 * `pnpm build`), and a value a build bakes into a prerendered route then
 * differs from CI's: `ERWEB_PUBLIC_BASE_URL` made `robots.ts` prerender
 * `Disallow: /`, and the robots.txt spec failed on every machine but CI's
 * (#1730). `env -u` is in both BSD and GNU env.
 */
const LOCAL_BUILD = `env ${Object.keys(NEXT_SERVER_ENV)
  .map((key) => `-u ${key}`)
  .join(" ")} node_modules/.bin/next build`;

export default defineConfig({
  testDir: "./tests/functional",
  // Refuses to run against a server that is serving code older than the
  // working tree — the failure mode `reuseExistingServer` below creates. It is
  // local-only, because CI never reuses.
  globalSetup: "./tests/functional/global-setup.ts",
  // The contract gate on the mock's write responses (#1354).
  globalTeardown: "./tests/functional/global-teardown.ts",
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 2 : 0,
  ignoreSnapshots: process.platform !== "linux",
  outputDir: artifactsDir ? `${artifactsDir}/test-results` : "./test-results",
  reporter: [
    ["list"],
    [
      "html",
      {
        outputFolder: artifactsDir ? `${artifactsDir}/playwright-report` : "./playwright-report",
        open: "never",
      },
    ],
  ],
  expect: {
    // Regeneration (`--update-snapshots=all`) needs TWO consecutive identical
    // captures, and a full-page webkit shot of the longest screens (config
    // studio, tenant detail) takes ~3s each in the pinned container — the
    // default 5s budget fails the regeneration run while the ordinary
    // single-capture compare fits it comfortably. Scoped to regeneration so
    // CI's failure latency is unchanged.
    ...(process.env.UPDATE_BASELINES === "1" ? { timeout: 30_000 } : {}),
    // 0.0005 is ~840 pixels on a 1440x1170 full-page shot. The old 0.01 was
    // ~16,800, and a whole navigation item costs ~1,050 — measured in #292,
    // where adding one changed NO baseline at all.
    //
    // Tightening was blocked until the instability the old number was masking
    // was found and fixed. Five regenerate-and-compare cycles produced an
    // intermittent failure in two of five:
    //
    //     Expected an image 393px by 2237px, received 393px by 2257px.
    //
    // A twenty-pixel HEIGHT swing, which a per-element probe traced to the
    // config studio's version-history card: it rendered its heading with
    // nothing under it while its query was in flight (62px) and 82px once a
    // version arrived. The card now shows a skeleton instead, and the spec
    // waits for it. Five cycles at ratio **0** now pass, so what is left here
    // is margin for cross-architecture rasterization (baselines are
    // regenerated on arm64, CI compares on amd64) and nothing else.
    toHaveScreenshot: {
      maxDiffPixelRatio: 0.0005,
      animations: "disabled",
      // Hides the viewport-fixed next-chapter button, which otherwise drifts
      // over captured elements between runs (see the file).
      stylePath: "./tests/functional/screenshot.css",
    },
  },
  use: {
    baseURL: "http://localhost:3100",
    trace: "on-first-retry",
    video: "retain-on-failure",
    screenshot: "only-on-failure",
  },
  projects: [
    {
      name: "desktop-chromium",
      use: { ...devices["Desktop Chrome"], viewport: { width: 1440, height: 900 } },
    },
    { name: "mobile-safari", use: { ...devices["iPhone 15"] } },
    { name: "mobile-chrome", use: { ...devices["Pixel 7"] } },
  ],
  webServer: [
    {
      command: "node tests/mock-erserver/server.mjs",
      // Every response to a write is logged for the contract gate (#1354).
      env: { MOCK_WRITE_LOG },
      port: 8010,
      reuseExistingServer: !process.env.CI,
    },
    {
      // Built here when running locally, because `next start` serves whatever
      // `.next/` already holds: a direct `pnpm test:e2e` after editing source
      // otherwise tests the previous bundle and passes. CI builds in its own step
      // and takes the plain `start` branch; `make frontend` sets no `CI`, so it
      // builds here again.
      //
      // This closes the stale-*bundle* half only. `reuseExistingServer` means a
      // server already listening on 3100 is adopted as-is and this command never
      // runs, so a server left over from an earlier build keeps serving old code
      // — the same is true of the mock erserver above. `pnpm test:e2e:fresh`
      // is the one-command way out: it kills both and starts over.
      //
      // `globalSetup` above now DETECTS both halves instead of leaving the
      // reader to remember this paragraph: a stale server fails the run with
      // the remedy named, because the old symptom was tests that disagree with
      // CI for no visible reason.
      //
      // The local build runs without NEXT_SERVER_ENV (LOCAL_BUILD), so it builds
      // what CI builds; only `next start` gets the server's environment.
      command: process.env.CI
        ? "node_modules/.bin/next start --port 3100"
        : `${LOCAL_BUILD} && node_modules/.bin/next start --port 3100`,
      port: 3100,
      reuseExistingServer: !process.env.CI,
      // The default is 60s, which a cold `next build` exceeds. CI keeps the
      // default: there the command is `start` alone, and a start that needs
      // minutes is a failure worth surfacing as one.
      ...(process.env.CI ? {} : { timeout: 300_000 }),
      env: NEXT_SERVER_ENV,
    },
  ],
});
