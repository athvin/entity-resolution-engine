import { expect, test, type Page } from "@playwright/test";

/*
 * /integrations' connections board (#1631): "Connect once. Use it anywhere."
 * A shelf of connections, two datasets, and bindings made by dragging or by
 * the keyboard. Anonymous: the marketing site needs no session.
 */

const board = (page: Page) => page.getByTestId("connections-board");

async function openBoard(page: Page) {
  await page.goto("/integrations");
  const root = board(page);
  await root.scrollIntoViewIfNeeded();
  await expect(root).toHaveAttribute("data-ready", "");
  return root;
}

const binding = (page: Page, id: string) => board(page).getByTestId(`binding-${id}`);

test.describe("/integrations connections board", () => {
  test("opens with one Salesforce connection feeding both datasets", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    const root = await openBoard(page);
    await expect(binding(page, "salesforce-customers-in")).toHaveAttribute("data-on", "true");
    await expect(binding(page, "salesforce-accounts-in")).toHaveAttribute("data-on", "true");
    await expect(binding(page, "salesforce-accounts-out")).toHaveAttribute("data-on", "true");
    await expect(root.getByTestId("connection-salesforce-used")).toHaveText("used by 2 of 2");
    await expect(root.getByTestId("connection-salesforce")).toContainText(
      "One connection for every dataset",
    );
    await expect(root.getByTestId("connection-csv")).toContainText("Set up per dataset");
    await expect(root.getByTestId("connections-summary")).toHaveText(
      "6 bindings from 4 connections set up.",
    );
  });

  // A hidden binding still counts as overflow: one shifted past a column's
  // edge would make the phone page scroll sideways (#1626).
  test("never makes the page wider than the screen", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await openBoard(page);
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    );
    expect(overflow).toBeLessThanOrEqual(0);
  });

  test("attaches and removes a binding from the keyboard", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    const root = await openBoard(page);
    const attach = root.getByRole("button", { name: "CSV file into Customers" });
    await expect(attach).toHaveAttribute("aria-pressed", "false");
    await attach.focus();
    await page.keyboard.press("Enter");
    await expect(attach).toHaveAttribute("aria-pressed", "true");
    await expect(binding(page, "csv-customers-in")).toHaveAttribute("data-on", "true");
    await expect(binding(page, "csv-customers-in")).toContainText("On upload");
    // A per-dataset connection is one more setup per dataset that uses it.
    await expect(root.getByTestId("connections-summary")).toHaveText(
      "7 bindings from 5 connections set up.",
    );
    await expect(root.getByRole("status")).toHaveText("CSV file attached to Customers, in.");

    await root.getByRole("button", { name: "Remove CSV file from Customers, in" }).click();
    await expect(binding(page, "csv-customers-in")).toHaveAttribute("data-on", "false");
    await expect(attach).toHaveAttribute("aria-pressed", "false");
    // Focus is not lost with the binding: it lands on the toggle that brings it back.
    await expect(attach).toBeFocused();
  });

  test("a webhook cannot bring records in", async ({ page }) => {
    const root = await openBoard(page);
    await expect(root.getByRole("button", { name: "Signed webhook into Accounts" })).toBeDisabled();
  });

  test("dragging a connection onto a dataset's side binds it", async ({ page, isMobile }) => {
    test.skip(isMobile, "dragging is the pointer shortcut; phones use the In and Out buttons");
    const root = await openBoard(page);
    const grip = root.getByTestId("connection-api").locator(".conn-grip");
    const dock = root.getByTestId("dock-accounts-out");
    // Centred, not merely in view: scrolled to the top edge, the grip sits
    // under the sticky site header and the press lands on the header.
    await grip.evaluate((element) => {
      element.scrollIntoView({ block: "center" });
    });
    const from = await grip.boundingBox();
    if (!from) throw new Error("no grip");
    await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
    await page.mouse.down();
    await dock.scrollIntoViewIfNeeded();
    const to = await dock.boundingBox();
    if (!to) throw new Error("no dock");
    await page.mouse.move(to.x + to.width / 2, to.y + to.height / 2, { steps: 8 });
    await expect(dock).toHaveAttribute("data-over", "");
    await page.mouse.up();
    await expect(binding(page, "api-accounts-out")).toHaveAttribute("data-on", "true");
    await expect(binding(page, "api-accounts-out")).toContainText("Read any time");
  });

  test("connections board poster visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await openBoard(page);
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden; }',
    });
    await expect(page.locator("#connections")).toHaveScreenshot("marketing-connections-board.png");
  });
});

test.describe("/integrations connections board without JavaScript", () => {
  test.use({ javaScriptEnabled: false });

  test("is a poster of six bindings, Salesforce on both datasets", async ({ page }) => {
    await page.goto("/integrations");
    await expect(board(page).locator('.conn-binding[data-on="true"]')).toHaveCount(6);
  });
});
