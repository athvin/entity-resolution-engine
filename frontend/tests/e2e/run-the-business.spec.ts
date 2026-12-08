import { readFileSync } from "node:fs";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";

import { openPasswordForm, snap } from "./helpers";

/**
 * The M5 slice of the full-stack story: the operator freezes a real tenant and
 * the freeze is enforced by the engine's own guards, then the audit trail shows
 * the whole episode with a person attached. Requires `make frontend-dev` +
 * `make frontend-seed`.
 */

/** The dataset the seed resolved its corpus into. Read rather than assumed:
 * an org can hold several, and only the seed knows which one it filled. */
function dataset(): string {
  const file = path.join(__dirname, "..", "..", "dev", ".state", "expected.json");
  return (JSON.parse(readFileSync(file, "utf8")) as { dataset: string }).dataset;
}

function org(): string {
  const file = path.join(__dirname, "..", "..", "dev", ".state", "expected.json");
  return (JSON.parse(readFileSync(file, "utf8")) as { org: string }).org;
}

async function login(page: Page, email: string): Promise<void> {
  await page.goto("/login");
  await openPasswordForm(page);
  await page.getByLabel("Email").fill(email);
  await page.getByLabel("Password").fill("password-123!");
  await page.getByTestId("login-submit").click();
  await page.waitForURL(/\/(dashboard|admin)/);
}

test.describe.serial("run the business", () => {
  test("a workspace admin changes the role of an invited member and removes them", async ({
    page,
    browser,
    isMobile,
  }) => {
    test.skip(isMobile, "one browser exercises the durable membership writes");
    await login(page, "admin@acme.dev");
    const workspace = org();
    await page.goto(`/${workspace}/settings/members`);
    const email = `membership-${String(Date.now())}@example.test`;
    await page.getByTestId("invite-email").fill(email);
    await page.getByTestId("invite-role").selectOption("viewer");
    await page.getByTestId("invite-submit").click();
    const link = await page.getByTestId("invite-link").locator("code").innerText();
    const guest = await browser.newContext({ baseURL: new URL(page.url()).origin });
    try {
      const invite = await guest.newPage();
      await invite.goto(new URL(link, page.url()).pathname);
      await invite.getByTestId("invite-password").fill("a-very-long-password");
      await invite.getByTestId("invite-accept").click();
      await expect(invite).toHaveURL(/\/dashboard$/);
    } finally {
      await guest.close();
    }
    await page.reload();
    const role = page.getByTestId(`member-role-${email}`);
    const saved = page.waitForResponse(
      (r) => r.request().method() === "PATCH" && r.url().includes("/members/"),
    );
    await role.selectOption("steward");
    expect((await saved).status()).toBe(200);
    await page.reload();
    await expect(role).toHaveValue("steward");
    const removed = page.waitForResponse(
      (r) => r.request().method() === "DELETE" && r.url().includes("/members/"),
    );
    await page.getByRole("button", { name: `Remove ${email}` }).click();
    expect((await removed).status()).toBe(200);
    await page.reload();
    await expect(role).toHaveCount(0);
  });

  test("the operator suspends the tenant and the engine refuses work", async ({ page }) => {
    await login(page, "root@er.dev");
    await page.goto(`/admin/tenants/${org()}`);
    await expect(page.getByTestId("tenant-detail")).toContainText("active");
    await snap(page, "tenant-before-suspend");

    await page.getByTestId("suspend-org").click();
    await expect(page.getByTestId("tenant-detail")).toContainText("suspended");
    await snap(page, "tenant-suspended");

    // The refusal comes from the same control-plane guard production uses,
    // through the tenant's own BFF path — not from UI state. Wait until the
    // ENGINE's own view of the org says suspended first: the UI flips on the
    // admin response, and asserting the refusal in that window once enqueued
    // a real train on a tenant the operator had just frozen.
    await expect
      .poll(
        async () => {
          const detail = await page.request.get(`/api/admin/orgs/${org()}`);
          return ((await detail.json()) as { state?: string }).state;
        },
        { timeout: 15_000 },
      )
      .toBe("suspended");
    const refused = await page.request.post(
      `/api/orgs/${org()}/datasets/${dataset()}/jobs/submit`,
      {
        data: { kind: "train", intent: "e2e-lifecycle-freeze-check" },
      },
    );
    expect(refused.status()).toBe(409);

    await page.getByTestId("resume-org").click();
    await expect(page.getByTestId("tenant-detail")).toContainText("active");
    await expect(page.getByTestId("suspend-org")).toBeVisible();
    await snap(page, "tenant-resumed");
  });

  test("the audit trail shows the episode with the person attached", async ({ page }) => {
    await login(page, "admin@acme.dev");
    await page.goto(`/${org()}/settings/audit`);
    const rows = page.getByTestId("audit-rows");
    await expect(rows).toContainText("org.suspend");
    await expect(rows).toContainText("org.resume");
    await expect(rows).toContainText("root@er.dev");
    await snap(page, "tenant-audit-trail");
  });

  test("stewards cannot read the audit trail", async ({ page }) => {
    await login(page, "steward@acme.dev");
    await page.goto(`/${org()}/settings/audit`);
    await expect(page.getByTestId("audit-forbidden")).toContainText("admin-only");
  });

  test("the operator's global feed merges control plane and app tiers", async ({ page }) => {
    await login(page, "root@er.dev");
    await page.goto("/admin/audit");
    await expect(page.getByTestId("audit-control-plane")).toContainText("org.suspend");
    await expect(page.getByTestId("audit-app")).toContainText("auth.login");
    await snap(page, "global-audit");
  });
});
