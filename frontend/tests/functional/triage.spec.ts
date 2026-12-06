import { expect, test, type Page, type Route } from "@playwright/test";

import { DS, login, triageOrg, USERS } from "./helpers";
import { recordAnimations, seenAnimations } from "./motion";

/** The M3 acceptance gate: a 20-item triage entirely by keyboard on desktop
 * and entirely by swipe on the mobile projects — each project against its own
 * private queue, so parallel runs never race. */

async function openInbox(page: Page, projectName: string) {
  await login(page, USERS.steward);
  await page.goto(`/${triageOrg(projectName)}/${DS}/reviews`);
}

test.describe("steward triage", () => {
  test("20 reviews by keyboard alone", async ({ page, isMobile }, testInfo) => {
    test.skip(isMobile, "keyboard triage is the desktop path; swipe is below");
    await openInbox(page, testInfo.project.name);
    await expect(page.getByTestId("decision-panel")).toBeVisible();

    // Hold the first two writes so the first response lands after the next
    // keyboard decision is already pending.
    const saved = new Set<string>();
    page.on("response", (response) => {
      if (
        response.ok() &&
        response.request().method() === "POST" &&
        response.url().endsWith("/resolve")
      ) {
        saved.add(response.url());
      }
    });
    const first = Promise.withResolvers<Route>();
    const second = Promise.withResolvers<Route>();
    let received = 0;
    const resolutions = "**/reviews/*/resolve";
    await page.route(resolutions, (route) => {
      if (received++ === 0) first.resolve(route);
      else second.resolve(route);
    });

    for (let index = 0; index < 20; index += 1) {
      const active = await page
        .getByTestId("review-list")
        .locator("[aria-current=true]")
        .getAttribute("data-testid");
      // m / n / x in rotation — all three verdicts get exercised.
      const key = ["m", "n", "x"][index % 3] ?? "m";
      await page.keyboard.press(key);
      // The resolved row leaves the list (optimistic removal).
      await expect(async () => {
        const current = await page
          .getByTestId("review-list")
          .locator("[aria-current=true]")
          .getAttribute("data-testid");
        expect(current).not.toBe(active);
      }).toPass({ timeout: 5_000 });
      if (index === 1) {
        const [earlier, later] = await Promise.all([first.promise, second.promise]);
        await earlier.continue();
        await expect(page.getByTestId("last-resolution-chip")).toBeVisible();
        await later.continue();
        await page.unroute(resolutions);
      }
    }
    await expect.poll(() => saved.size, { timeout: 15_000 }).toBe(20);
    await expect(page.getByTestId("last-resolution-chip")).toBeVisible();
  });

  test("j and k move the cursor without resolving", async ({ page, isMobile }, testInfo) => {
    test.skip(isMobile, "cursor keys are desktop-only");
    await openInbox(page, testInfo.project.name);
    // The row's id, not its text: a row gains its two records' names when the
    // names read lands, so its text can change under a cursor that has not
    // moved, and "back on the first row" has to mean the same row.
    const current = () =>
      page.getByTestId("review-list").locator("[aria-current=true]").getAttribute("data-testid");
    const first = await current();
    await page.keyboard.press("j");
    const second = await current();
    expect(second).not.toBe(first);
    await page.keyboard.press("k");
    expect(await current()).toBe(first);
  });

  test("20 reviews by swipe alone", async ({ page, isMobile }, testInfo) => {
    test.skip(!isMobile, "swipe is the phone path");
    // Twenty sequential gestures, each followed by a poll for the next card:
    // the cost is twenty round trips through the mobile layout, and the card
    // carries the whole field-compare grid. The default 30s is Playwright's
    // generic one rather than a budget chosen for this shape -- it runs in
    // ~11s locally and WebKit on a loaded CI runner is several times slower,
    // which left no headroom and timed out mid-loop on all three attempts.
    // Raised rather than shortened: what this test is for is that twenty
    // swipes each advance the queue, not that they are quick.
    test.setTimeout(120_000);
    await openInbox(page, testInfo.project.name);

    for (let index = 0; index < 20; index += 1) {
      const card = page.getByTestId("swipe-card");
      // The label and the box have to come from the SAME card, under one
      // retry. `toBeVisible()` resolving does not mean the node survives the
      // next call: each decision re-renders the queue, so the element React
      // had when the assertion passed can be detached by the time
      // `boundingBox()` runs -- and a detached element reports no box, which
      // read as "swipe card has no box" and failed the test outright. WebKit
      // lost that race in half of local runs. `toBeVisible()` inside the loop
      // is the wait, so a mid-swap resolution costs a retry rather than the
      // run.
      const grabCard = async () => {
        for (let attempt = 0; attempt < 20; attempt += 1) {
          await expect(card).toBeVisible();
          const before = await card.textContent();
          const box = await card.boundingBox();
          if (box) return { before, box };
        }
        throw new Error("swipe card never reported a box");
      };
      const { before, box } = await grabCard();
      const startX = box.x + box.width / 2;
      const startY = box.y + Math.min(60, box.height / 4);
      const direction = index % 2 === 0 ? 1 : -1; // alternate match / no-match
      await page.mouse.move(startX, startY);
      await page.mouse.down();
      await page.mouse.move(startX + direction * 80, startY, { steps: 4 });
      await page.mouse.move(startX + direction * 170, startY, { steps: 6 });
      await page.mouse.up();
      await expect(async () => {
        const after = await page.getByTestId("swipe-card").textContent();
        expect(after).not.toBe(before);
      }).toPass({ timeout: 5_000 });
    }
    await expect(page.getByTestId("last-resolution-chip")).toBeVisible();
  });

  test("select-all walks the whole filter and typed-confirm gates the batch", async ({
    page,
    isMobile,
  }) => {
    test.skip(isMobile, "bulk selection is the desktop grid path");
    await login(page, USERS.steward);
    await page.goto("/selectall-dev/default/reviews");
    await expect(page.getByTestId("review-list")).toBeVisible();

    // Header checkbox selects every LOADED row; the banner offers the rest.
    await page.getByTestId("select-all-loaded").check();
    await expect(page.getByTestId("bulk-bar")).toContainText("50 selected");
    await expect(page.getByTestId("select-all-banner")).toBeVisible();

    await page.getByTestId("select-whole-filter").click();
    await expect(page.getByTestId("bulk-bar")).toContainText("130 selected");

    // Past the 100-item threshold the cost is retyped before it is paid.
    await page.getByTestId("bulk-match").click();
    const dialog = page.getByRole("dialog", { name: "Resolve 130 reviews" });
    await expect(dialog).toBeVisible();
    const confirm = dialog.getByRole("button", { name: "Match all" });
    await expect(confirm).toBeDisabled();
    await dialog.getByRole("textbox").fill("130");
    await recordAnimations(page);
    const [response] = await Promise.all([
      page.waitForResponse((r) => r.url().includes("/reviews/bulk-resolve")),
      confirm.click(),
    ]);
    // The server's answer: one staged action per decided review, in one batch
    // under the 200-item chunk (#1354; it reports no failure count).
    const body = (await response.json()) as { action_ids: string[] };
    expect(body.action_ids).toHaveLength(130);
    await expect(page.getByTestId("inbox-empty")).toBeVisible({ timeout: 10_000 });
    // Emptied while the steward watched: the one moment the inbox marks (#1348).
    // Polled: the empty state can be visible a frame before its mark starts,
    // and CI read the recorder in exactly that frame.
    await expect.poll(() => seenAnimations(page)).toContain("mark-in");
  });

  test("bulk resolve lands as one batch with one reconcile job", async ({
    page,
    isMobile,
  }, testInfo) => {
    test.skip(isMobile, "bulk selection is the desktop grid path");
    await openInbox(page, testInfo.project.name);
    const boxes = page.getByTestId("review-list").locator("input[type=checkbox]");
    // Rows 30+: far from the queue head the concurrent keyboard-20 test consumes.
    for (let index = 30; index < 33; index += 1) {
      await boxes.nth(index).check();
    }
    await expect(page.getByTestId("bulk-bar")).toContainText("3 selected");
    const [response] = await Promise.all([
      page.waitForResponse((r) => r.url().includes("/reviews/bulk-resolve")),
      page.getByTestId("bulk-match").click(),
    ]);
    const body = (await response.json()) as { action_ids: string[]; apply_job?: string };
    expect(body.action_ids).toHaveLength(3);
    expect(body.apply_job).toBeTruthy();
    await expect(page.getByTestId("bulk-bar")).toHaveCount(0);
  });

  /**
   * O12a. The round trip is what matters: a view saved on one visit has to be
   * APPLIED on the next, which means the stored definition must survive the
   * trip back onto the band selector. A view that saves and then restores the
   * WRONG filter is the silent-wrongness shape — the reader believes they are
   * looking at a narrowed queue and are not.
   */
  test("a saved view survives a reload and restores its filter", async ({
    page,
    isMobile,
  }, testInfo) => {
    test.skip(isMobile, "the views bar is the desktop filter row");
    await openInbox(page, testInfo.project.name);
    await expect(page.getByTestId("views-bar")).toBeVisible();

    // Nothing filtered yet, so saving is refused by the control itself.
    await expect(page.getByTestId("view-add")).toBeDisabled();

    await page.getByTestId("band-filter").selectOption("high");
    await expect(page.getByTestId("view-add")).toBeEnabled();
    await page.getByTestId("view-add").click();
    await page.getByTestId("view-name").fill("High confidence");
    await Promise.all([
      page.waitForResponse((r) => r.url().includes("/views") && r.request().method() === "POST"),
      page.getByTestId("view-save").click(),
    ]);
    await expect(page.getByTestId("view-High confidence")).toBeVisible();

    // The round trip: reload, clear the filter, and the saved view restores it.
    await page.reload();
    await expect(page.getByTestId("view-High confidence")).toBeVisible();
    await page.getByTestId("band-filter").selectOption("all");
    await page.getByTestId("view-High confidence").click();
    await expect(page.getByTestId("band-filter")).toHaveValue("high");
  });

  /**
   * V6, and it belongs in the MUTATING tier even though it writes only to the
   * BFF's own Postgres: asking stores a row, and the rendering specs run
   * against a shared read-only tenant whose baselines a stored recommendation
   * would move.
   *
   * This is the one test that crosses the whole seam — badge → BFF route →
   * review detail → record pair → the scripted model → the store → back to the
   * badge. The unit tier can prove the parse and the store in isolation; only
   * this proves the route assembles the right request from two upstream reads.
   */
  test("asks the model to adjudicate a pair and shows the answer as a suggestion", async ({
    page,
    isMobile,
  }, testInfo) => {
    test.skip(isMobile, "the recommendation sits in the desktop decision panel");
    await openInbox(page, testInfo.project.name);
    await expect(page.getByTestId("decision-panel")).toBeVisible();

    // Nothing has been asked for this pair yet, which is a different state from
    // "asked and got nothing".
    await expect(page.getByTestId("recommendation-request")).toBeVisible();

    const [response] = await Promise.all([
      page.waitForResponse(
        (r) => r.url().includes("/recommend") && r.request().method() === "POST",
      ),
      page.getByTestId("recommendation-request").click(),
    ]);
    expect(response.status()).toBe(200);

    const badge = page.getByTestId("recommendation");
    await expect(badge).toBeVisible();
    // The verdict in plain words, not the wire value.
    await expect(page.getByTestId("recommendation-verdict")).toContainText("same entity");
    await expect(page.getByTestId("recommendation-confidence")).toContainText("86%");
    await expect(page.getByTestId("recommendation-reasoning")).toContainText("Same email");
    // The advisory framing is the point of the whole surface: it must never
    // read as a decision already taken.
    await expect(badge).toContainText("AI suggests");
    await expect(badge).toContainText("your resolve below is what counts");
    // And the three resolve buttons are still the only way to act.
    await expect(page.getByTestId("resolve-match")).toBeEnabled();
  });

  /**
   * V6's bulk half. The thing worth proving end to end is that the cap is a
   * REFUSAL and not a trim: a truncating cap would answer 200 here and leave
   * blank badges that read as "the model had no opinion" rather than "we did
   * not ask".
   */
  test("asks about several pairs at once, and refuses past the cost cap", async ({
    page,
    isMobile,
  }, testInfo) => {
    test.skip(isMobile, "bulk selection is the desktop grid path");
    // The PER-PROJECT queue, not `selectall-dev`. My first draft used the
    // latter for its 50 loaded rows and raced the select-all test, which
    // resolves that whole tenant and leaves an empty inbox — `review-list`
    // simply was not there. The header comment on this file already says the
    // rule: each project gets its own queue so parallel runs never race.
    await openInbox(page, testInfo.project.name);
    await expect(page.getByTestId("review-list")).toBeVisible();

    // Rows 35+, clear of the head the keyboard-20 test consumes and of the
    // 30–33 window bulk-resolve uses. Asking does not resolve anything, so
    // these rows stay put for the over-cap check below.
    const boxes = page.getByTestId("review-list").locator("input[type=checkbox]");
    for (let index = 35; index < 38; index += 1) {
      await boxes.nth(index).check();
    }
    await expect(page.getByTestId("bulk-recommend")).toContainText("Ask AI (3)");

    const [response] = await Promise.all([
      page.waitForResponse((r) => r.url().includes("/reviews/recommend-bulk")),
      page.getByTestId("bulk-recommend").click(),
    ]);
    expect(response.status()).toBe(200);
    const body = (await response.json()) as { answered: number; asked: number };
    expect(body.asked).toBe(3);
    expect(body.answered).toBe(3);
    await expect(page.getByTestId("bulk-recommend-note")).toContainText("Asked about 3 pairs");

    // Eleven selected is one past the cap, and the control refuses rather than
    // quietly asking about ten of them.
    for (let index = 38; index < 46; index += 1) {
      await boxes.nth(index).check();
    }
    await expect(page.getByTestId("bulk-recommend")).toContainText("Ask AI (11)");
    await expect(page.getByTestId("bulk-recommend")).toBeDisabled();
  });
});
