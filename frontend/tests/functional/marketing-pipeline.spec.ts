import { expect, test, type Page } from "@playwright/test";

/*
 * /product's pipeline builder (#1626): one dataset, Accounts, with sources on
 * their own cadence, the run, and destinations out of the golden record.
 * Anonymous: the marketing site needs no session.
 */

const builder = (page: Page) => page.getByTestId("pipeline-builder");

async function openBuilder(page: Page) {
  await page.goto("/product");
  const root = builder(page);
  await root.scrollIntoViewIfNeeded();
  // Hydrated: the controls that change the pipeline only appear then.
  await expect(root).toHaveAttribute("data-ready", "");
  return root;
}

test.describe("/product pipeline builder", () => {
  test("opens on three sources and three destinations", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    const root = await openBuilder(page);
    for (const key of ["salesforce", "api", "csv"]) {
      await expect(root.getByTestId(`pipeline-source-${key}`)).toHaveAttribute("data-on", "true");
    }
    for (const key of ["writeback", "reads", "webhook"]) {
      await expect(root.getByTestId(`pipeline-destination-${key}`)).toHaveAttribute(
        "data-on",
        "true",
      );
    }
    await expect(root.getByTestId("pipeline-destination-export")).toHaveAttribute(
      "data-on",
      "false",
    );
    // The finished day, with nothing left waiting at midnight.
    await expect(root.getByTestId("pipeline-clock")).toHaveText("24:00");
    await expect(root.getByTestId("pipeline-waiting")).toHaveText("0");
    await expect(root.getByTestId("pipeline-play")).toBeHidden();
  });

  // Hidden pieces and the parked playhead still count as overflow: once they
  // sat past the column's edge and the phone page scrolled sideways.
  test("never makes the page wider than the screen", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await openBuilder(page);
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    );
    expect(overflow).toBeLessThanOrEqual(0);
  });

  test("adds and removes pieces from the keyboard, and the calls follow", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    const root = await openBuilder(page);
    const calls = root.getByTestId("pipeline-calls");
    await expect(calls.getByTestId("pipeline-call-dest-webhook")).toContainText(
      "POST /v1/orgs/$ER_ORG/webhooks",
    );

    // Removing a piece retracts it, and focus lands on the button that adds it back.
    await root.getByRole("button", { name: "Remove Signed webhook as a destination" }).focus();
    await page.keyboard.press("Enter");
    await expect(root.getByTestId("pipeline-destination-webhook")).toHaveAttribute(
      "data-on",
      "false",
    );
    await expect(calls.getByTestId("pipeline-call-dest-webhook")).toHaveCount(0);
    const addBack = root.getByRole("button", { name: "Add Signed webhook as a destination" });
    await expect(addBack).toBeFocused();

    await page.keyboard.press("Enter");
    await expect(root.getByTestId("pipeline-destination-webhook")).toHaveAttribute(
      "data-on",
      "true",
    );
    await expect(
      root.getByRole("button", { name: "Remove Signed webhook as a destination" }),
    ).toBeFocused();

    // A fourth destination brings its own call.
    await root.getByRole("button", { name: "Add CSV export as a destination" }).click();
    await expect(calls.getByTestId("pipeline-call-dest-export")).toContainText(
      "POST /v1/orgs/$ER_ORG/datasets/accounts/exports",
    );
    await expect(calls.getByTestId("pipeline-call-dest-export")).toContainText(
      '{"kind":"golden","format":"csv"}',
    );

    // Without Salesforce on either side, no connection is set up.
    await root.getByRole("button", { name: "Remove Salesforce as a source" }).click();
    await root.getByRole("button", { name: "Remove Salesforce as a destination" }).click();
    await expect(calls.getByTestId("pipeline-call-connection")).toHaveCount(0);
  });

  test("a source's cadence is its schedule", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    const root = await openBuilder(page);
    const pull = root.getByTestId("pipeline-call-source-salesforce");
    await expect(pull).toContainText('"cron":"15 * * * *"');
    await root.getByTestId("pipeline-source-salesforce").getByText("Every day").click();
    await expect(pull).toContainText('"cron":"0 1 * * *"');
    await expect(pull).toContainText("Pull Accounts every day");
  });

  test("the day plays once the builder is seen, and the run sweeps up what arrived", async ({
    page,
  }) => {
    const root = await openBuilder(page);
    // The day panel is what starts it: on a phone the whole builder is too
    // tall to ever be 40% on screen.
    await root.getByRole("region", { name: "One example day" }).scrollIntoViewIfNeeded();
    await expect(root).toHaveAttribute("data-playing", "true");
    await expect(root).toHaveAttribute("data-playing", "false", { timeout: 25_000 });
    await expect(root.getByTestId("pipeline-clock")).toHaveText("24:00");
    await expect(root.getByTestId("pipeline-status-webhook")).toHaveText(
      "endpoint called, midnight",
    );
  });

  test("pipeline builder poster visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await openBuilder(page);
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden; }',
    });
    await expect(page.locator("#pipeline")).toHaveScreenshot("marketing-pipeline-builder.png");
  });
});

test.describe("/product pipeline builder without JavaScript", () => {
  test.use({ javaScriptEnabled: false });

  test("is a poster of three sources and three destinations", async ({ page }) => {
    await page.goto("/product");
    const root = builder(page);
    await expect(root.locator('.pipe-in .pipe-slot[data-on="true"]')).toHaveCount(3);
    await expect(root.locator('.pipe-out .pipe-slot[data-on="true"]')).toHaveCount(3);
    await expect(root.getByTestId("pipeline-calls")).toContainText("records/ingest");
  });
});
