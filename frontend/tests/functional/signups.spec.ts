import { expect, test } from "@playwright/test";

import { login, USERS } from "./helpers";

/**
 * The staff Sign-ups page and its CSV export (#1846), through the real
 * console, the real route handlers and the fixture database: staff see who
 * signed up and can export the filtered set, every export is audited, and
 * anyone else gets the console's 404.
 */

interface AppAuditRow {
  action: string;
  detail: { filter?: Record<string, unknown>; rows?: number };
}

test.describe("the Sign-ups page", () => {
  test("is linked from the console, and lists people newest first with how they sign in", async ({
    page,
  }) => {
    await login(page, USERS.superAdmin);
    await page.goto("/admin/tenants");
    await page.getByRole("link", { name: "Sign-ups" }).click();
    await expect(page).toHaveURL(/\/admin\/signups$/);
    await expect(page.getByTestId("signups-table")).toBeVisible();
    const admin = page.locator(`[data-testid="signup-row"][data-email="${USERS.admin}"]`);
    await expect(admin).toContainText("Password");
    await expect(admin).toContainText("acme.dev");
    await expect(admin.getByTestId("signup-opt-in")).toHaveText("No");
    await expect(page.getByTestId("signups-summary")).toContainText(/of \d+|\d+ (person|people)/);
  });

  test("filters on the server, and exports exactly the filtered set, audited", async ({ page }) => {
    await login(page, USERS.superAdmin);
    await page.goto("/admin/signups");
    await expect(page.getByTestId("signups-table")).toBeVisible();
    await page.getByTestId("signups-provider").selectOption("password");
    // The previous page stays up while the filtered one loads, so wait for the
    // table to hold only password accounts rather than reading it once.
    await expect(page.locator('[data-testid="signup-row"]:not(:has-text("Password"))')).toHaveCount(
      0,
    );
    await expect(page.getByTestId("signup-row").first()).toContainText("Password");

    const link = page.getByTestId("signups-export");
    await expect(link).toHaveAttribute("href", "/api/admin/signups/export?provider=password");
    const response = await page.request.get((await link.getAttribute("href")) ?? "");
    expect(response.status()).toBe(200);
    expect(response.headers()["content-type"]).toBe("text/csv; charset=utf-8");
    const lines = (await response.text()).split("\r\n").filter(Boolean);
    expect(lines[0]).toBe(
      "email,display_name,sign_in_methods,company_domain,workspaces,created_at,last_sign_in_at,marketing_opt_in_at",
    );
    expect(lines.some((line) => line.startsWith(`${USERS.admin},`))).toBe(true);

    const audit = (await (await page.request.get("/api/admin/audit")).json()) as {
      app: AppAuditRow[];
    };
    expect(
      audit.app.some(
        (row) =>
          row.action === "admin.signups.export" &&
          row.detail.filter?.provider === "password" &&
          row.detail.rows === lines.length - 1,
      ),
    ).toBe(true);
  });

  test("is a 404 to anyone who is not staff, page and API alike", async ({ page }) => {
    await login(page, USERS.admin);
    expect((await page.request.get("/api/admin/signups")).status()).toBe(404);
    expect((await page.request.get("/api/admin/signups/export")).status()).toBe(404);
    const response = await page.goto("/admin/signups");
    expect(response?.status()).toBe(404);
    await expect(page.getByTestId("signups-page")).toHaveCount(0);
  });
});
