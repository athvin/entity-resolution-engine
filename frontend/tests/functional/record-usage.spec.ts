import { expect, test, type Page } from "@playwright/test";

import { DS, login, ORG, USERS } from "./helpers";

/**
 * The record allowance, where a member meets it (#1522): the Usage page, and
 * the dashboard's "Needs attention" when the org is over its allowance or
 * refusing new records. Every mock org is unlimited, so the allowance
 * states and the free plan are stubbed at the BFF route, in the server's
 * `OrgUsage` shape.
 */

async function stubUsage(
  page: Page,
  records: number,
  allowance: number,
  plan: "free" | null = null,
) {
  // The free plan has no buffer: its limit is its allowance (#1619).
  const limit = plan === "free" ? allowance : allowance + Math.ceil(allowance / 10);
  await page.route(`**/api/orgs/${ORG}/record-usage`, (route) =>
    route.fulfill({
      json: {
        unit: "records",
        records,
        plan,
        allowance,
        remaining: Math.max(0, allowance - records),
        over_allowance: records > allowance,
        limit,
        at_limit: records >= limit,
        datasets: [{ name: "default", records, snapshot: 12 }],
      },
    }),
  );
}

test.describe("the record allowance", () => {
  test("the Usage page shows connected records, and an unlimited org is never refused", async ({
    page,
  }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/settings/usage`);
    await expect(page.getByTestId("record-usage-total")).toContainText("812");
    await expect(page.getByTestId("record-usage-standing")).toHaveAttribute(
      "data-standing",
      "unlimited",
    );
    await expect(page.getByTestId("settings-tab-usage")).toBeVisible();
  });

  test("over the allowance, the dashboard says new records are still accepted up to the limit", async ({
    page,
  }) => {
    await login(page, USERS.viewer);
    await stubUsage(page, 1_050, 1_000);
    await page.goto(`/${ORG}/${DS}/dashboard`);
    const nudges = page.getByTestId("attention-nudges");
    await expect(nudges).toContainText("Over your record allowance");
    await expect(nudges).toContainText("accepted up to 1,100");
    await nudges.getByRole("link", { name: "See usage" }).click();
    await expect(page).toHaveURL(new RegExp(`/${ORG}/settings/usage$`));
  });

  test("at the limit, the dashboard says new records are refused", async ({ page }) => {
    await login(page, USERS.viewer);
    await stubUsage(page, 1_100, 1_000);
    await page.goto(`/${ORG}/${DS}/dashboard`);
    await expect(page.getByTestId("attention-nudges")).toContainText("New records are refused");
  });

  test("on the free plan, the Usage page names the plan and how to upgrade", async ({ page }) => {
    await login(page, USERS.viewer);
    await stubUsage(page, 120, 200, "free");
    await page.goto(`/${ORG}/settings/usage`);
    await expect(page.getByTestId("record-usage-plan")).toHaveText("Free plan — 200 records");
    await expect(page.getByTestId("record-usage-standing")).toContainText(
      "80 records left on the free plan.",
    );
    await expect(
      page.getByTestId("record-usage-upgrade").getByRole("link", { name: "sales@dupezero.com" }),
    ).toHaveAttribute("href", "mailto:sales@dupezero.com");
  });

  test("a free workspace holding 200 records is told new records are refused", async ({ page }) => {
    await login(page, USERS.viewer);
    await stubUsage(page, 200, 200, "free");
    await page.goto(`/${ORG}/${DS}/dashboard`);
    await expect(page.getByTestId("attention-nudges")).toContainText(
      "New records are refused: the free plan's 200 records are used",
    );
  });
});
