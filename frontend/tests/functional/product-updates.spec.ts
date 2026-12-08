import { expect, test, type Browser, type Page } from "@playwright/test";

import { chooseGoogleAccount, login, triageOrg, USERS } from "./helpers";

/**
 * The product-update opt-in (#1847), end to end: unticked at /welcome and
 * /join, given there only by ticking it, and withdrawn and given again through
 * the same choice in Settings → Profile — with the staff Sign-ups view showing
 * what was stored.
 *
 * Every address carries the device project: the projects share one mock and
 * one database.
 */

function project(): string {
  return test.info().project.name;
}

/** The person's own choice, as Settings → Profile shows it after a reload. */
async function settingsChoice(page: Page, org: string) {
  await page.goto(`/${org}/settings/profile`);
  const box = page.getByTestId("email-product-updates");
  await expect(box).toBeEnabled();
  return box;
}

/** Staff's view of one person's stored choice. */
async function staffSees(browser: Browser, email: string): Promise<string | null> {
  const context = await browser.newContext();
  const page = await context.newPage();
  await login(page, USERS.superAdmin);
  const response = await page.request.get("/api/admin/signups?opted_in=1");
  const body = (await response.json()) as {
    rows: { email: string; marketing_opt_in_at: string | null }[];
  };
  await context.close();
  return body.rows.find((row) => row.email === email)?.marketing_opt_in_at ?? null;
}

test.describe("at /welcome", () => {
  test("is off by default; Settings opts in, withdraws and opts in again", async ({
    page,
    browser,
  }) => {
    const email = `quiet.${project()}@updates.test`;
    await chooseGoogleAccount(page.context(), { sub: `sub-${email}`, email, name: "Quiet" });
    await page.goto("/api/auth/sso/google/start");
    await expect(page).toHaveURL(/\/welcome$/);
    await page.getByTestId("welcome-continue").click();
    await page.getByTestId("welcome-name").fill(`Quiet ${project()}`);
    await page.getByTestId("welcome-name-next").click();
    await expect(page.getByTestId("welcome-updates")).not.toBeChecked();
    // The terms alone are enough to go on; the opt-in is never required.
    await page.getByTestId("welcome-terms").check();
    await page.getByTestId("welcome-submit").click();
    await expect(page.getByTestId("welcome-ready")).toBeVisible({ timeout: 20_000 });
    const org = `quiet-${project()}`;

    let box = await settingsChoice(page, org);
    await expect(box).not.toBeChecked();
    expect(await staffSees(browser, email)).toBeNull();

    await box.check();
    await expect(page.getByTestId("email-preferences-saved")).toContainText("Saved");
    box = await settingsChoice(page, org);
    await expect(box).toBeChecked();
    expect(await staffSees(browser, email)).not.toBeNull();

    // Withdrawal is the same control, and survives a reload.
    await box.uncheck();
    await expect(page.getByTestId("email-preferences-saved")).toContainText(
      "no more product update emails",
    );
    box = await settingsChoice(page, org);
    await expect(box).not.toBeChecked();
    expect(await staffSees(browser, email)).toBeNull();

    await box.check();
    await expect(page.getByTestId("email-preferences-saved")).toContainText("Saved");
    await expect(await settingsChoice(page, org)).toBeChecked();
  });

  test("a founder who ticks it is opted in from the start", async ({ page }) => {
    const email = `keen.${project()}@updates.test`;
    await chooseGoogleAccount(page.context(), { sub: `sub-${email}`, email, name: "Keen" });
    await page.goto("/api/auth/sso/google/start");
    await page.getByTestId("welcome-continue").click();
    await page.getByTestId("welcome-name").fill(`Keen ${project()}`);
    await page.getByTestId("welcome-name-next").click();
    await page.getByTestId("welcome-updates").check();
    await page.getByTestId("welcome-terms").check();
    await page.getByTestId("welcome-submit").click();
    await expect(page.getByTestId("welcome-ready")).toBeVisible({ timeout: 20_000 });
    await expect(await settingsChoice(page, `keen-${project()}`)).toBeChecked();
  });
});

test.describe("at /join", () => {
  test("is off by default, and a member who ticks it is opted in", async ({ browser, page }) => {
    const email = `member.${project()}@updates.test`;
    const org = triageOrg(project());
    const admin = await browser.newContext();
    const adminPage = await admin.newPage();
    await login(adminPage, USERS.admin);
    const invited = await adminPage.request.post(`/api/orgs/${org}/members`, {
      data: { email, role: "viewer" },
    });
    expect(invited.status()).toBe(201);
    await admin.close();

    await chooseGoogleAccount(page.context(), { sub: `sub-${email}`, email });
    await page.goto("/api/auth/sso/google/start");
    await expect(page).toHaveURL(/\/join$/);
    const box = page.getByTestId("join-updates");
    await expect(box).not.toBeChecked();
    await box.check();
    await page.getByTestId("join-submit").click();
    await expect(page).toHaveURL(new RegExp(`/${org}(/|$)`));
    await expect(await settingsChoice(page, org)).toBeChecked();
  });
});
