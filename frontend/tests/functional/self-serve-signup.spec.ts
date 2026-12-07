import { expect, test, type Browser, type Page } from "@playwright/test";

import { chooseGoogleAccount, login, triageOrg, USERS } from "./helpers";

/**
 * Self-serve signup (#1402), end to end: Google sign-in through the mock IdP,
 * /welcome, real provisioning phases from the mock er-server, the free plan,
 * and "Try again" after a forced failure.
 *
 * Every name carries the project, because the device projects share one mock
 * and one database; nothing here invites as admin into a shared org.
 */

function project(): string {
  return test.info().project.name;
}

async function arriveAsFounder(page: Page, label: string): Promise<string> {
  const email = `${label}.${project()}@founders.test`;
  await chooseGoogleAccount(page.context(), { sub: `sub-${email}`, email, name: label });
  await page.goto("/api/auth/sso/google/start");
  await expect(page).toHaveURL(/\/welcome$/);
  return email;
}

/** Walk /welcome's beats (#1403): identity, name, what it resolves, create. */
async function createWorkspace(page: Page, name: string) {
  await page.getByTestId("welcome-continue").click();
  await page.getByTestId("welcome-name").fill(name);
  await page.getByTestId("welcome-name-next").click();
  await page.getByTestId("welcome-type-account").check();
  await page.getByTestId("welcome-terms").check();
  await page.getByTestId("welcome-submit").click();
}

test.describe("founding a workspace", () => {
  test("a founder creates a workspace and lands in it, on the free plan", async ({ page }) => {
    await arriveAsFounder(page, "founder");
    const name = `Founder ${project()}`;
    await createWorkspace(page, name);
    await expect(page.getByTestId("welcome-progress")).toBeVisible();
    const slug = `founder-${project()}`;
    // The ready beat holds until the founder chooses to go in (#1403).
    await expect(page.getByTestId("welcome-ready")).toBeVisible({ timeout: 20_000 });
    await page.getByTestId("welcome-open").click();
    await expect(page).toHaveURL(new RegExp(`/${slug}(/|$)`));

    const usage = await page.request.get(`/api/orgs/${slug}/record-usage`);
    expect(usage.ok()).toBe(true);
    expect(await usage.json()).toMatchObject({ plan: "free", allowance: 200, limit: 200 });
    const session = (await (await page.request.get("/api/auth/session")).json()) as {
      memberships: { org: string; role: string }[];
    };
    expect(session.memberships).toContainEqual({ org: slug, role: "admin" });
    // The founder chose accounts, so the workspace holds accounts (#1721).
    const datasets = await page.request.get(`/api/orgs/${slug}/datasets`);
    expect(datasets.ok()).toBe(true);
    expect(await datasets.json()).toContainEqual(
      expect.objectContaining({ name: "default", entity_type: "account" }),
    );
  });

  test("a failed provisioning says so, and Try again finishes the same workspace", async ({
    page,
  }) => {
    await arriveAsFounder(page, "flaky");
    // `flaky-…` makes the mock's first POST /v1/orgs fail (server.mjs).
    await createWorkspace(page, `Flaky ${project()}`);
    await expect(page.getByTestId("welcome-failed")).toBeVisible();
    const slug = `flaky-${project()}`;
    // No membership points at the org that was never created.
    const before = (await (await page.request.get("/api/auth/session")).json()) as {
      memberships: { org: string }[];
    };
    expect(before.memberships.map((m) => m.org)).not.toContain(slug);

    await page.getByTestId("welcome-retry").click();
    await expect(page.getByTestId("welcome-ready")).toBeVisible({ timeout: 20_000 });
    await page.getByTestId("welcome-open").click();
    await expect(page).toHaveURL(new RegExp(`/${slug}(/|$)`));
  });

  test("a reserved address is refused with a suggestion", async ({ page }) => {
    await arriveAsFounder(page, "reserved");
    await createWorkspace(page, "Pricing");
    await expect(page.getByTestId("welcome-error")).toContainText("can't be a workspace address");
    await expect(page.getByTestId("welcome-suggestion")).toContainText(/pricing-\d/);
  });

  test("someone an invite is waiting for gets no workspace, even calling the endpoint directly", async ({
    browser,
    page,
  }) => {
    const email = `invited.${project()}@founders.test`;
    await inviteAs(browser, triageOrg(project()), email);
    await chooseGoogleAccount(page.context(), { sub: `sub-${email}`, email });
    await page.goto("/api/auth/sso/google/start");
    await expect(page).toHaveURL(/\/join$/);
    // The pending identity is held; skip /welcome and post straight at the API.
    const response = await page.request.post("/api/auth/signup/workspace", {
      data: { display_name: `Fork ${project()}`, entity_type: "person", terms_accepted: true },
    });
    expect(response.status()).toBe(409);
    expect(await response.json()).toMatchObject({ detail: { redirect: "/join" } });
  });
});

async function inviteAs(browser: Browser, org: string, email: string): Promise<void> {
  const context = await browser.newContext();
  const page = await context.newPage();
  await login(page, USERS.admin);
  const response = await page.request.post(`/api/orgs/${org}/members`, {
    data: { email, role: "viewer" },
  });
  expect(response.status()).toBe(201);
  await context.close();
}
