import { expect, test, type BrowserContext, type Page } from "@playwright/test";

import { DS, login, ORG, USERS } from "./helpers";

/**
 * Sign in with Google (#1399), end to end against the mock IdP
 * (tests/mock-erserver/oidc.mjs) — the real start and callback routes, the
 * real openid-client checks, a real RS256-signed ID token.
 *
 * Who signs in is the `mock_oidc` cookie on localhost: the mock's account
 * chooser reads it. Each subject carries the project name, because the device
 * projects run in parallel against the same fixture users and one shared mock.
 */

interface ChosenAccount {
  sub?: string;
  email?: string;
  email_verified?: boolean;
  hd?: string;
  name?: string;
  aud?: string;
  nonce?: string;
  exp_offset?: number;
  state?: string;
}

async function chooseGoogleAccount(context: BrowserContext, account: ChosenAccount | null) {
  await context.clearCookies({ name: "mock_oidc" });
  if (account === null) return; // no choice made: the person cancelled
  await context.addCookies([
    {
      name: "mock_oidc",
      value: Buffer.from(JSON.stringify(account)).toString("base64url"),
      domain: "localhost",
      path: "/",
    },
  ]);
}

function subject(label: string): string {
  return `${label}-${test.info().project.name}`;
}

async function hasSession(context: BrowserContext): Promise<boolean> {
  return (await context.cookies()).some((cookie) => cookie.name === "er_session");
}

/** Count CSP reports and console violations for the whole flow. */
function watchCsp(page: Page): () => string[] {
  const seen: string[] = [];
  page.on("request", (request) => {
    if (request.url().includes("/api/csp-report")) seen.push(`report: ${request.url()}`);
  });
  page.on("console", (message) => {
    if (/Content[- ]Security[- ]Policy/i.test(message.text())) seen.push(message.text());
  });
  return () => seen;
}

test.describe("Sign in with Google", () => {
  test("link from Profile, then sign back in with Google and land where password login would", async ({
    page,
    context,
  }) => {
    const csp = watchCsp(page);
    const sub = subject("steward");
    await login(page, USERS.steward);
    await page.goto(`/${ORG}/settings/profile`);
    await chooseGoogleAccount(context, { sub, email: "steward.google@acme.dev", name: "Sam" });
    await page.getByTestId("google-link").click();
    await expect(page).toHaveURL(new RegExp(`/${ORG}/settings/profile\\?google=linked$`));
    await expect(page.getByTestId("google-link-result")).toHaveText("Google account linked.");
    await expect(
      page.getByTestId("google-identity").filter({ hasText: "steward.google@acme.dev" }),
    ).toBeVisible();

    // Sign out, then back in through Google alone.
    await context.clearCookies({ name: "er_session" });
    await page.goto("/login");
    await page.getByTestId("login-google").click();
    await expect(page).toHaveURL(new RegExp(`/${ORG}/${DS}/dashboard$`));
    await expect(page.getByTestId("dashboard")).toBeVisible();

    // `next` off-site is dropped, not followed.
    await context.clearCookies({ name: "er_session" });
    await page.goto(
      `/api/auth/sso/google/start?next=${encodeURIComponent("https://evil.example/")}`,
    );
    await expect(page).toHaveURL(new RegExp(`^http://localhost:3100/${ORG}/${DS}/dashboard$`));

    expect(csp()).toEqual([]);

    // Leave the shared fixture user as we found it.
    await page.goto(`/${ORG}/settings/profile`);
    const mine = page.getByTestId("google-identity").filter({ hasText: "steward.google@acme.dev" });
    await mine.getByTestId("google-unlink").click();
    await expect(mine).toHaveCount(0);
  });

  test("a Google account linked to someone else cannot be linked again", async ({
    browser,
    page,
    context,
  }) => {
    const sub = subject("taken");
    await login(page, USERS.admin);
    await page.goto(`/${ORG}/settings/profile`);
    await chooseGoogleAccount(context, { sub, email: "admin.google@acme.dev" });
    await page.getByTestId("google-link").click();
    await expect(page).toHaveURL(/google=linked$/);

    const other = await browser.newContext();
    const viewer = await other.newPage();
    await login(viewer, USERS.viewer);
    await viewer.goto(`/${ORG}/settings/profile`);
    await chooseGoogleAccount(other, { sub, email: "admin.google@acme.dev" });
    await viewer.getByTestId("google-link").click();
    await expect(viewer).toHaveURL(/google=taken$/);
    await expect(viewer.getByTestId("google-link-result")).toContainText("already linked");
    await other.close();

    const mine = page.getByTestId("google-identity").filter({ hasText: "admin.google@acme.dev" });
    await mine.getByTestId("google-unlink").click();
    await expect(mine).toHaveCount(0);
  });

  test("a password account is never signed in by a Google account claiming its email", async ({
    page,
    context,
  }) => {
    await chooseGoogleAccount(context, { sub: subject("takeover"), email: USERS.admin });
    await page.goto("/login");
    await page.getByTestId("login-google").click();
    await expect(page).toHaveURL(/\/login\?error=sso_no_access$/);
    await expect(page.getByTestId("login-error")).toContainText("ask your admin for an invite");
    expect(await hasSession(context)).toBe(false);
    expect((await page.request.get("/api/auth/session")).status()).toBe(401);
  });

  const refusals: [string, ChosenAccount | null, string][] = [
    ["a cancelled account chooser", null, "sso_state"],
    ["a tampered state", { state: "tampered" }, "sso_state"],
    ["an ID token for another client (aud)", { aud: "someone-else" }, "sso_state"],
    ["an expired ID token", { exp_offset: -7200 }, "sso_state"],
    ["an ID token from another attempt (nonce)", { nonce: "not-this-attempt" }, "sso_state"],
    ["an unverified Google email", { email_verified: false }, "sso_unverified"],
  ];
  for (const [label, tamper, code] of refusals) {
    test(`refuses ${label} with ?error=${code} and no session`, async ({ page, context }) => {
      await chooseGoogleAccount(
        context,
        tamper === null ? null : { sub: subject("refused"), email: "who@acme.dev", ...tamper },
      );
      await page.goto("/api/auth/sso/google/start");
      await expect(page).toHaveURL(new RegExp(`/login\\?error=${code}$`));
      await expect(page.getByTestId("login-error")).toBeVisible();
      expect(await hasSession(context)).toBe(false);
    });
  }

  test("a callback URL replayed after use is refused", async ({ page, context }) => {
    let callback: string | undefined;
    page.on("request", (request) => {
      if (request.url().includes("/api/auth/sso/google/callback")) callback = request.url();
    });
    await chooseGoogleAccount(context, { sub: subject("replay"), email: "replay@acme.dev" });
    await page.goto("/api/auth/sso/google/start");
    await expect(page).toHaveURL(/\/login\?error=sso_no_access$/);
    expect(callback).toBeDefined();
    await page.goto(callback ?? "/");
    await expect(page).toHaveURL(/\/login\?error=sso_state$/);
  });
});
