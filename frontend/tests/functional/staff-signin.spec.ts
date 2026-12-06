import { expect, test, type Browser, type BrowserContext, type Page } from "@playwright/test";

import { chooseGoogleAccount, DS, login, ORG, USERS } from "./helpers";

/**
 * The staff rule (#1401), end to end through the mock IdP: a dupezero.com
 * Google Workspace account — `hd` AND the email's domain AND a verified email —
 * is a super admin, re-checked on every sign-in, on a session that dies 12
 * hours after it was made. The rule's full table and the fake-clock lifetime
 * are tests/unit/staff-rule.test.ts; this proves the browser sees them.
 *
 * Addresses are unique per device project, because the projects run in
 * parallel against one mock and one database.
 */

const STAFF_DOMAIN = "dupezero.com";
const TWELVE_HOURS_S = 12 * 60 * 60;

function staffAddress(label: string): string {
  return `${label}.${test.info().project.name}@${STAFF_DOMAIN}`;
}

async function signInWithGoogle(page: Page): Promise<void> {
  await page.goto("/login");
  await page.getByTestId("login-google").click();
}

async function sessionUser(page: Page) {
  const response = await page.request.get("/api/auth/session");
  if (!response.ok()) return null;
  const body = (await response.json()) as {
    user: { id: string; isSuperAdmin: boolean; superAdminSource: string | null };
  };
  return body.user;
}

/** The app tier's audit trail, read by the fixture operator in its own context. */
async function auditActions(browser: Browser, userId: string): Promise<string[]> {
  const context = await browser.newContext();
  const page = await context.newPage();
  await login(page, USERS.superAdmin);
  const response = await page.request.get("/api/admin/audit");
  expect(response.status()).toBe(200);
  const body = (await response.json()) as {
    app: { userId: string; action: string; detail: { reason?: string } }[];
  };
  await context.close();
  return body.app
    .filter((row) => row.userId === userId && row.detail.reason === "google_domain")
    .map((row) => row.action)
    .sort();
}

async function sessionCookieLifetime(context: BrowserContext): Promise<number> {
  const cookie = (await context.cookies()).find((c) => c.name === "er_session");
  expect(cookie).toBeDefined();
  return (cookie?.expires ?? 0) - Date.now() / 1000;
}

test.describe("the staff rule", () => {
  test("a dupezero.com Workspace account is a super admin, on /admin, for 12 hours", async ({
    page,
    context,
    browser,
  }) => {
    const email = staffAddress("staff");
    await chooseGoogleAccount(context, { sub: `sub-${email}`, email, hd: STAFF_DOMAIN });
    await signInWithGoogle(page);
    await expect(page).toHaveURL(/\/admin\/tenants$/);
    await expect(page.getByTestId("staff-source")).toHaveText(
      "Signed in as staff through dupezero.com Google Workspace",
    );

    const user = await sessionUser(page);
    expect(user).toMatchObject({ isSuperAdmin: true, superAdminSource: "google_domain" });
    // The cookie dies with the session: 12 hours, not the ordinary 30 days.
    const lifetime = await sessionCookieLifetime(context);
    expect(lifetime).toBeGreaterThan(TWELVE_HOURS_S - 120);
    expect(lifetime).toBeLessThanOrEqual(TWELVE_HOURS_S);

    expect(await auditActions(browser, user?.id ?? "")).toEqual(["user.super_admin.granted"]);
  });

  test("an @dupezero.com address without hd is not staff, and takes the normal path", async ({
    page,
    context,
  }) => {
    // A consumer Google account registered on a dupezero.com address: the
    // address looks right, and Google asserts no Workspace behind it.
    const email = staffAddress("lookalike");
    await chooseGoogleAccount(context, { sub: `sub-${email}`, email });
    await signInWithGoogle(page);
    await expect(page).toHaveURL(/\/welcome$/);
    expect(await sessionUser(page)).toBeNull();
  });

  test("hd=dupezero.com with an address on another domain is not staff", async ({
    page,
    context,
  }) => {
    const email = `elsewhere.${test.info().project.name}@gmail.test`;
    await chooseGoogleAccount(context, { sub: `sub-${email}`, email, hd: STAFF_DOMAIN });
    await signInWithGoogle(page);
    await expect(page).toHaveURL(/\/welcome$/);
    expect(await sessionUser(page)).toBeNull();
  });

  test("a domain grant that no longer holds is revoked: /admin is 404, old sessions end", async ({
    browser,
    page,
    context,
  }) => {
    const email = staffAddress("leaver");
    const sub = `sub-${email}`;

    // The first browser signs in as staff and keeps its session.
    const staffContext = await browser.newContext();
    const staffPage = await staffContext.newPage();
    await chooseGoogleAccount(staffContext, { sub, email, hd: STAFF_DOMAIN });
    await signInWithGoogle(staffPage);
    await expect(staffPage).toHaveURL(/\/admin\/tenants$/);
    const userId = (await sessionUser(staffPage))?.id ?? "";

    // The same Google account comes back without hd: no longer staff.
    await chooseGoogleAccount(context, { sub, email });
    await signInWithGoogle(page);
    await expect(page).toHaveURL(/\/login\?error=no-workspace$/);
    expect(await sessionUser(page)).toMatchObject({ isSuperAdmin: false });
    const consolePage = await page.goto("/admin/tenants");
    expect(consolePage?.status()).toBe(404);
    expect((await page.request.get("/api/admin/audit")).status()).toBe(404);

    // The staff-era session in the other browser is gone, not merely demoted.
    expect((await staffPage.request.get("/api/admin/audit")).status()).toBe(401);
    await staffContext.close();

    expect(await auditActions(browser, userId)).toEqual([
      "user.super_admin.granted",
      "user.super_admin.revoked",
    ]);
  });

  test("a super admin by domain can view as a tenant, under the impersonation banner", async ({
    page,
    context,
  }) => {
    const email = staffAddress("impersonator");
    await chooseGoogleAccount(context, { sub: `sub-${email}`, email, hd: STAFF_DOMAIN });
    await signInWithGoogle(page);
    await expect(page).toHaveURL(/\/admin\/tenants$/);

    await page.getByTestId(`view-as-${ORG}`).click();
    await page.getByTestId(`view-as-${ORG}-viewer`).click();
    await expect(page).toHaveURL(new RegExp(`/${ORG}/${DS}/dashboard$`));
    await expect(page.getByTestId("impersonation-banner")).toContainText(
      `Viewing ${ORG} as viewer`,
    );
    await page.getByTestId("impersonation-exit").click();
    await expect(page).toHaveURL(/\/admin\/tenants$/);
  });
});
