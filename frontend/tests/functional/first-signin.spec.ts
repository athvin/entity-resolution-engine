import { expect, test, type Browser, type BrowserContext } from "@playwright/test";

import { chooseGoogleAccount, login, ORG, USERS, triageOrg, wizardOrg } from "./helpers";

/**
 * The first-sign-in router (#1400), end to end through the mock IdP: a new
 * Google account is either a member joining a workspace that invited it, or a
 * founder — and a member must never be offered a workspace of their own.
 *
 * Invites go to the per-project mutable orgs (the fixture admin administers
 * them) with addresses unique to the project, because the device projects run
 * in parallel against one mock and one database.
 */

function address(label: string): string {
  return `${label}.${test.info().project.name}@new.test`;
}

/** The admin invites `email` into `org`; returns the invite token. */
async function invite(browser: Browser, org: string, email: string, role: string) {
  const context = await browser.newContext();
  const page = await context.newPage();
  await login(page, USERS.admin);
  const response = await page.request.post(`/api/orgs/${org}/members`, {
    data: { email, role },
  });
  expect(response.status()).toBe(201);
  const body = (await response.json()) as { link: string; google?: boolean };
  await context.close();
  expect(body.google).toBe(true);
  return body.link.slice(body.link.indexOf("/invite/") + "/invite/".length);
}

async function membershipsOf(context: BrowserContext) {
  const page = context.pages()[0] ?? (await context.newPage());
  const response = await page.request.get("/api/auth/session");
  if (!response.ok()) return null;
  const body = (await response.json()) as { memberships: { org: string; role: string }[] };
  return body.memberships;
}

test.describe("the first sign-in with Google", () => {
  test("an invite link with the matching email joins at the invite's role", async ({
    browser,
    page,
    context,
  }) => {
    const org = triageOrg(test.info().project.name);
    const email = address("link");
    const token = await invite(browser, org, email, "steward");
    await chooseGoogleAccount(context, { sub: `sub-${email}`, email, name: "Lin K" });
    await page.goto(`/invite/${token}`);
    await page.getByTestId("invite-google").click();
    await expect(page).toHaveURL(/\/join$/);
    await expect(page.getByTestId("join-summary")).toHaveText(
      `You're joining Mutable (${org}) as steward, invited by Ada Admin.`,
    );
    await page.getByTestId("join-submit").click();
    await expect(page).toHaveURL(new RegExp(`/${org}(/|$)`));
    expect(await membershipsOf(context)).toContainEqual({ org, role: "steward" });
  });

  test("no link at all: a pending invite for the verified email reaches /join", async ({
    browser,
    page,
    context,
  }) => {
    const org = triageOrg(test.info().project.name);
    const email = address("nolink");
    await invite(browser, org, email, "viewer");
    await chooseGoogleAccount(context, { sub: `sub-${email}`, email });
    await page.goto("/login");
    await page.getByTestId("login-google").click();
    await expect(page).toHaveURL(/\/join$/);

    // A member is never offered a workspace of their own, typed URL included.
    await page.goto("/welcome");
    await expect(page).toHaveURL(/\/join$/);

    // Abandoning /join creates no account; Join (pressed twice) creates one membership.
    await page.getByTestId("join-submit").dblclick();
    await expect(page).toHaveURL(new RegExp(`/${org}(/|$)`));
    const memberships = await membershipsOf(context);
    expect(memberships?.filter((m) => m.org === org)).toEqual([{ org, role: "viewer" }]);
  });

  test("two pending invites in different orgs are both listed, and both joined", async ({
    browser,
    page,
    context,
  }) => {
    const project = test.info().project.name;
    const [first, second] = [triageOrg(project), wizardOrg(project)].sort() as [string, string];
    const email = address("two");
    await invite(browser, first, email, "steward");
    // Never "admin" here: members.spec's last-admin guard relies on these
    // orgs keeping exactly one admin.
    await invite(browser, second, email, "viewer");
    await chooseGoogleAccount(context, { sub: `sub-${email}`, email });
    await page.goto("/api/auth/sso/google/start");
    await expect(page).toHaveURL(/\/join$/);
    await expect(page.getByTestId("join-choice")).toHaveCount(2);
    await page.getByTestId("join-submit").click();
    await expect(page).toHaveURL(new RegExp(`/${first}(/|$)`));
    const memberships = await membershipsOf(context);
    expect(memberships).toContainEqual({ org: first, role: "steward" });
    expect(memberships).toContainEqual({ org: second, role: "viewer" });
  });

  test("only an expired invite: say so and who to ask, with founding as the smaller option", async ({
    page,
    context,
  }) => {
    // Fixture: lapsed@acme.dev's invite to Acme (dev) expired (test-fixtures.ts).
    await chooseGoogleAccount(context, {
      sub: `sub-lapsed-${test.info().project.name}`,
      email: "lapsed@acme.dev",
    });
    await page.goto("/api/auth/sso/google/start");
    await expect(page).toHaveURL(/\/join$/);
    await expect(page.getByTestId("join-summary")).toHaveText(
      "Your invite to Acme (dev) expired — ask Ada Admin to resend it.",
    );
    await expect(page.getByTestId("join-submit")).toHaveCount(0);
    await page.getByTestId("join-found-instead").click();
    await expect(page).toHaveURL(/\/welcome$/);
  });

  test("a password account with the same email is refused, and gets no session", async ({
    page,
    context,
  }) => {
    await chooseGoogleAccount(context, {
      sub: `sub-pw-${test.info().project.name}`,
      // This password identity has no invitations in any workspace.
      email: "password-only@acme.dev",
    });
    await page.goto("/api/auth/sso/google/start");
    await expect(page).toHaveURL(/\/login\?error=sso_password_account$/);
    await expect(page.getByTestId("login-error")).toHaveText(
      "this email has a password account — sign in with it, then link Google in Settings → Profile",
    );
    expect(await membershipsOf(context)).toBeNull();
  });

  test("nobody matches: a founder is offered /welcome", async ({ page, context }) => {
    const email = address("founder");
    await chooseGoogleAccount(context, { sub: `sub-${email}`, email });
    await page.goto("/api/auth/sso/google/start");
    await expect(page).toHaveURL(/\/welcome$/);
    await expect(page.getByTestId("welcome-email")).toContainText(email);
  });

  test("an invite cannot be claimed with an unverified or a different Google email", async ({
    browser,
    page,
    context,
  }) => {
    const org = triageOrg(test.info().project.name);
    const email = address("claim");
    const token = await invite(browser, org, email, "viewer");

    await chooseGoogleAccount(context, { sub: `sub-other-${email}`, email: address("other") });
    await page.goto(`/api/auth/sso/google/start?invite=${token}`);
    await expect(page).toHaveURL(/\/login\?error=sso_invite_email$/);

    await chooseGoogleAccount(context, { sub: `sub-unv-${email}`, email, email_verified: false });
    await page.goto(`/api/auth/sso/google/start?invite=${token}`);
    await expect(page).toHaveURL(/\/login\?error=sso_unverified$/);
    expect(await membershipsOf(context)).toBeNull();
  });

  test("/join and /welcome are not reachable without a Google sign-in", async ({ page }) => {
    await page.goto("/join");
    await expect(page).toHaveURL(/\/login\?error=sso_state$/);
    await page.goto("/welcome");
    await expect(page).toHaveURL(/\/login\?error=sso_state$/);
    expect(ORG).toBeTruthy();
  });
});
