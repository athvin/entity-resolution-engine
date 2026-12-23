import { expect, test } from "@playwright/test";

import { DS, login, openPasswordForm, ORG, USERS } from "./helpers";

test.describe("login screen", () => {
  // `/` is the public landing page now, so the invariant this protects moved
  // with the dispatcher to `/app`: the signed-in entry point must not be
  // reachable without a session, and must carry the visitor back after login.
  test("the portal entry redirects to /login when no session cookie is present", async ({
    page,
  }) => {
    await page.goto("/app");
    await expect(page).toHaveURL(/\/login\?next=%2Fapp$/);
  });

  test("the landing page is reachable with no session", async ({ page }) => {
    const response = await page.goto("/");
    expect(response?.status()).toBe(200);
    await expect(page).toHaveURL(/\/$/);
    await expect(page.getByTestId("marketing-hero")).toBeVisible();
  });

  test("renders the front door: Google first, the password form one press away", async ({
    page,
  }) => {
    await page.goto("/login");
    await expect(page.getByTestId("login-card")).toBeVisible();
    await expect(page.getByTestId("login-google")).toBeVisible();
    await expect(page.getByLabel("Email")).toBeHidden();
    await openPasswordForm(page);
    await expect(page.getByLabel("Email")).toBeVisible();
    await expect(page.getByLabel("Password")).toBeVisible();
    await expect(page.getByTestId("login-submit")).toBeVisible();
  });

  // One click from the always-dark website, so never a white page between them.
  test("the account pages are dark whatever the visitor's theme", async ({ page }) => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.goto("/login");
    await expect(page.getByTestId("login-card")).toBeVisible();
    await expect(page.locator("html")).toHaveClass("dark");

    await page.evaluate(() => {
      localStorage.setItem("theme", "light");
    });
    await page.reload();
    await expect(page.getByTestId("login-card")).toBeVisible();
    await expect(page.locator("html")).toHaveClass("dark");

    for (const path of ["/reset", "/reset/not-a-token", "/invite/not-a-token"]) {
      await page.goto(path);
      await expect(page.locator("html"), path).toHaveClass("dark");
    }

    // The visitor's own choice is untouched, and applies again once signed in.
    await login(page, USERS.steward);
    await page.goto(`/${ORG}/${DS}/dashboard`);
    await expect(page.locator("html")).toHaveClass("light");
  });

  test("the logo goes back to the website's home page", async ({ page }) => {
    await page.goto("/login");
    const home = page.getByRole("link", { name: "DupeZero home" });
    await expect(home).toHaveAttribute("href", "/");
    const box = await home.boundingBox();
    expect(box?.height).toBeGreaterThanOrEqual(44);
    await home.click();
    await expect(page).toHaveURL(/\/$/);
    await expect(page.getByTestId("marketing-hero")).toBeVisible();
  });

  test("deep links carry a next parameter through the redirect", async ({ page }) => {
    await page.goto("/acme/default/dashboard");
    await expect(page).toHaveURL(/\/login\?next=%2Facme%2Fdefault%2Fdashboard$/);
  });
});
