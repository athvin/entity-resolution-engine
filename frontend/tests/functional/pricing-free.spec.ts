import { expect, test } from "@playwright/test";
import { mockPricing } from "./mock-pricing";

/**
 * /pricing says it plainly (#1632): creating an account is free, and the free
 * plan holds up to 200 records — before any price, and in the calculator for
 * any count at or under it. "Start free" is the front door's signup intent
 * (#1403), which the functional tier runs with signup on.
 */
test.describe("the free account on /pricing", () => {
  test("is said first, and Start free opens the door at Create your workspace", async ({
    page,
  }) => {
    await page.goto("/pricing");
    const line = page.getByTestId("pricing-free-line");
    await expect(line.getByRole("heading", { level: 2 })).toHaveText(
      "Create an account free — your first 200 records are on us.",
    );
    await page.getByTestId("pricing-start-free").click();
    await expect(page).toHaveURL(/\/login\?intent=signup$/);
    await expect(page.getByTestId("login-headline")).toHaveText("Create your workspace");
  });

  test("a count at or under 200 records prices as Free", async ({ page }) => {
    await mockPricing(page);
    await page.goto("/pricing?records=150#calculator");
    await expect(page.getByTestId("pricing-free")).toContainText("Up to 200 records at no cost");
    await expect(page.getByTestId("pricing-tier")).toHaveText("Free");
  });

  test("free account line @visual", async ({ page }) => {
    await page.goto("/pricing");
    const line = page.getByTestId("pricing-free-line");
    await expect(line).toBeVisible();
    await expect(line).toHaveScreenshot("pricing-free-line.png");
  });
});
