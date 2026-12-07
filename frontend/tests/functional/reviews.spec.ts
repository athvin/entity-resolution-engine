import { expect, test } from "@playwright/test";

import { DS, framesSettled, login, ORG, trackRecordPairReads, USERS, watchOrg } from "./helpers";
import { recordAnimations, seenAnimations } from "./motion";

// acme-dev review fixtures are render-only: resolving them would shift the
// dashboard's "14 reviews waiting" and the visual baselines under parallel
// projects. Everything that mutates runs against mutable-dev (see triage spec).
test.describe("review inbox — rendering", () => {
  test.beforeEach(async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/reviews`);
  });

  test("shows the queue, the staged banner, and the evidence waterfall", async ({
    page,
    isMobile,
  }) => {
    // What a staged decision really waits for (#1348): an apply job, which
    // nothing starts on its own. The banner used to promise "the current run".
    await expect(page.getByTestId("staged-banner")).toContainText(
      "3 decisions waiting to be applied.",
    );
    if (isMobile) {
      await expect(page.getByTestId("swipe-card")).toBeVisible();
      await expect(page.getByTestId("swipe-card")).toContainText("crm:C-1000");
    } else {
      await expect(page.getByTestId("review-list")).toContainText("crm:C-1000");
      // The shipped 1–100 projection, rendered verbatim: floor(0.62 × 100).
      await expect(page.getByTestId("decision-panel")).toContainText("62%");
    }
    const chart = page.getByTestId("waterfall-chart").first();
    await expect(chart).toContainText("email: agree — supports the match (+4.1)");
    await expect(chart).toContainText("birth date: disagree — argues against (-2.3)");
    // The value's rarity said apart from the field's own weight (#1523).
    await expect(chart).toContainText(
      "family name: agree — supports the match (+2.2, +0.4 of it because the value is uncommon)",
    );
    await expect(chart).toContainText("total match weight");
  });

  // The band scale (#1348): the pair placed between the dataset's own two
  // thresholds (acme-dev: 0.60 and 0.95), and why it is here, in its numbers.
  test("places the pair between the dataset's thresholds, and says why it is asking", async ({
    page,
  }) => {
    // The desktop panel stays in the DOM on a phone, hidden; the swipe card
    // carries the scale there. Whichever is showing is the one checked.
    const sentence = page.getByTestId("band-sentence").filter({ visible: true }).first();
    await expect(sentence).toContainText(
      "62%: just above your review threshold of 60%; close enough to ask you rather than leave it apart.",
    );
    await expect(page.getByTestId("band-marker").filter({ visible: true }).first()).toBeVisible();
  });

  test("explains why each pair is here and filters by reason", async ({ page, isMobile }) => {
    test.skip(isMobile, "the filter control is identical; keep the matrix lean");
    await expect(page.getByTestId("decision-panel")).toContainText(
      "scored between your review threshold and auto-merge",
    );
    await page.getByTestId("reason-filter").selectOption("never_unsatisfiable");
    await expect(page.getByTestId("review-list")).toContainText("crm:C-1013");
    await expect(page.getByTestId("review-list")).not.toContainText("crm:C-1000");
  });

  test("the confidence band narrows the queue and says what it hides", async ({
    page,
    isMobile,
  }) => {
    test.skip(isMobile, "the filter control is identical; keep the matrix lean");
    // A steward with a long queue clears it fastest from the top. The queue is
    // FIFO by review id and had no way to say so.
    await expect(page.getByTestId("review-list")).toContainText("crm:C-1000");
    await page.getByTestId("band-filter").selectOption("high");
    // The fixture's probabilities run 0.820 upward in 0.005 steps, so only the
    // tail reaches 0.90.
    await expect(page.getByTestId("review-list")).not.toContainText("crm:C-1000");
    await expect(page.getByTestId("review-list")).toContainText("crm:C-1012");

    // ...and the escalation it necessarily excludes is DISCLOSED. A
    // `never_unsatisfiable` item carries no probability — it is a structural
    // contradiction, not a scored pair — and it is the most urgent thing in the
    // queue. Vanishing behind a slider is how it goes unanswered for months.
    await expect(page.getByTestId("unscored-hidden")).toContainText("no score");
    await expect(page.getByTestId("review-list")).not.toContainText("crm:C-1013");

    // Clearing the band brings it back, and the disclosure goes with it.
    await page.getByTestId("band-filter").selectOption("all");
    await expect(page.getByTestId("review-list")).toContainText("crm:C-1013");
    await expect(page.getByTestId("unscored-hidden")).toHaveCount(0);
  });

  test("viewers cannot act", async ({ page, isMobile }) => {
    if (isMobile) {
      const bar = page.getByTestId("mobile-action-bar");
      await expect(bar.getByRole("button", { name: "Match" })).toBeDisabled();
    } else {
      await expect(page.getByTestId("resolve-match")).toBeDisabled();
      await expect(page.getByTestId("review-list").locator("input[type=checkbox]")).toHaveCount(0);
    }
  });

  test("the decision panel compares the two records field by field", async ({ page, isMobile }) => {
    // Both layouts are in the DOM (one CSS-hidden), so scope to the live one.
    const host = page.getByTestId(isMobile ? "swipe-card" : "decision-panel");
    const grid = host.getByTestId("field-compare-grid");
    await expect(grid).toBeVisible();

    // Both sides' values, and a headline counting the IDENTITY fields only —
    // `updated_at_source` differs for nearly every pair and must not inflate it.
    await expect(grid).toContainText("Bob");
    await expect(grid).toContainText("Robert");
    await expect(grid).toContainText("4 identifying fields differ");
    await expect(grid).toContainText("Updated at source");

    // A differing field is marked, an agreeing one is not — and difference is
    // never carried by colour alone (the icon's label is the second signal).
    await expect(host.getByTestId("compare-given_name")).toContainText("differs");
    await expect(host.getByTestId("compare-addr_city")).not.toContainText("differs");
    // The evidence waterfall still answers the other half of the question.
    await expect(host.getByTestId("waterfall-chart")).toBeVisible();
  });

  test("assertion library lists rules and the contradiction inspector names the cycle", async ({
    page,
  }) => {
    await page.getByTestId("tab-assertions").click();
    await expect(page.getByTestId("contradictions")).toContainText("1 rule conflict");
    await expect(page.getByTestId("contradictions")).toContainText("crm:C-1005");
    await expect(page.getByTestId("assertion-library")).toContainText("unmerge:01jm0e000000");
    // Viewers see no retract buttons.
    await expect(page.getByTestId("retract-01jmassert0000000000000003")).toHaveCount(0);
    // Retracted rows appear only when asked for.
    await expect(page.getByTestId("assertion-01jmassert0000000000000001")).toHaveCount(0);
    await page.getByText("show retracted").click();
    await expect(page.getByTestId("assertion-01jmassert0000000000000001")).toContainText(
      "retracted",
    );
  });

  test("review inbox visual baseline @visual", async ({ page }) => {
    await expect(page.getByTestId("staged-banner")).toBeVisible();
    await expect(page.getByTestId("waterfall-chart").first()).toContainText("total match weight");
    await expect(page).toHaveScreenshot("reviews.png", { fullPage: true });
  });
});

// The staged queue, applied (#1348). A decision is a staged action that only
// an apply job turns into a rule, and nothing starts one on its own, so the
// banner offers to. In the project's watch org, where that job runs.
test.describe("the staged queue", () => {
  test.skip(({ isMobile }) => isMobile, "the inbox keys are the desktop path");

  test("decisions wait until applied, and the banner says when they have been", async ({
    page,
  }, testInfo) => {
    test.setTimeout(90_000);
    const org = watchOrg(testInfo.project.name);
    await login(page, USERS.steward);
    await page.goto(`/${org}/${DS}/reviews`);
    await expect(page.getByTestId("decision-panel")).toBeVisible();

    const banner = page.getByTestId("staged-banner");
    const before = Number(
      ((await banner.count()) > 0 ? await banner.textContent() : "0")?.match(/\d+/)?.[0] ?? 0,
    );
    await page.keyboard.press("m");
    await expect(page.getByTestId("last-resolution-chip")).toHaveText(
      "staged: waits for the next apply job",
    );
    await page.keyboard.press("n");
    await expect(banner).toContainText(`${String(before + 2)} decisions waiting to be applied.`);

    await recordAnimations(page);
    await page.getByTestId("staged-apply").click();
    // The job that applies them, on its compact rail, then what it applied.
    await expect(page.getByTestId("staged-applied")).toHaveText(
      `${String(before + 2)} queued decisions applied.`,
      { timeout: 60_000 },
    );
    await expect(banner).toHaveCount(0);
    await expect.poll(() => seenAnimations(page)).toContain("rise-in");
  });
});

// #1357: the cursor's neighbours are fetched before a key lands on them.
test.describe("the next pair is already there", () => {
  test.skip(({ isMobile }) => isMobile, "the inbox keys are the desktop path");

  test("j lands on the next review's records with no skeleton", async ({ page }) => {
    const pairs = trackRecordPairReads(page);
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/reviews`);
    const panel = page.getByTestId("decision-panel");
    await expect(panel.getByTestId("field-compare-grid")).toBeVisible();
    // The first pair, and its neighbours' prefetch, have landed.
    await pairs.settled();
    await recordAnimations(page);
    await page.keyboard.press("j");
    await expect(panel).toContainText("crm:C-1001");
    await expect(panel.getByTestId("field-compare-grid")).toBeVisible();
    await framesSettled(page);
    // No skeleton was ever shown for it: its sheen would have started.
    expect(await seenAnimations(page)).not.toContain("sheen");
  });
});
