import { expect, test, type Page } from "@playwright/test";

import { DS, login, USERS, watchOrg } from "./helpers";
import { recordAnimations, seenAnimations } from "./motion";

/**
 * A run you can watch (#1345): the run page's rail follows the task ledger.
 *
 * Each test starts its own run in the project's watch org, where the mock
 * advances a job one task per poll of its ledger (`WATCH_ORGS` in the mock),
 * so a seven-task run takes about eight polls to finish. Started through the
 * API with a fresh intent rather than the Run-now button, so a retried test
 * never finds the button disabled by its own first attempt's run.
 */

test.describe.configure({ timeout: 120_000 });

async function startRun(page: Page, org: string): Promise<string> {
  const response = await page.request.post(`/api/orgs/${org}/datasets/${DS}/jobs/submit`, {
    data: {
      kind: "run_all_incremental",
      intent: `rail-${String(Date.now())}-${String(Math.random()).slice(2, 10)}`,
    },
  });
  expect(response.ok()).toBe(true);
  return ((await response.json()) as { id: string }).id;
}

const summary = (page: Page) => page.getByTestId("rail-summary");

/** Wait for the first poll to have planned the run, so the page is at rest. */
async function railAtRest(page: Page) {
  await expect(summary(page)).toContainText(/steps done/);
}

test.describe("the run rail", () => {
  test("follows a run it is watching, marks each step as it finishes, and lands the finish", async ({
    page,
  }, testInfo) => {
    const org = watchOrg(testInfo.project.name);
    await login(page, USERS.steward);
    const jobId = await startRun(page, org);
    await page.goto(`/${org}/${DS}/runs/${jobId}`);
    await railAtRest(page);
    await recordAnimations(page);

    await expect(summary(page)).toHaveText("All 7 steps done.", { timeout: 60_000 });
    await expect(page.getByTestId("job-success")).toHaveAttribute("data-watched", "true");
    // The finish card enters in the commit that marks it watched, so its
    // animation can start a frame after that attribute is visible.
    await expect.poll(() => seenAnimations(page)).toContain("scale-in");
    const seen = await seenAnimations(page);
    // Each finished step's mark, the summary line moving, a connector filling
    // (across or down, by the layout this device gets) and the finish card.
    expect(seen).toContain("mark-in");
    expect(seen).toContain("rise-in");
    expect(seen.some((name) => name === "bar-grow" || name === "bar-grow-y")).toBe(true);
    expect(seen).toContain("scale-in");
  });

  test("opened after the run finished, the same page is at rest", async ({ page }, testInfo) => {
    const org = watchOrg(testInfo.project.name);
    await login(page, USERS.steward);
    const jobId = await startRun(page, org);
    await page.goto(`/${org}/${DS}/runs/${jobId}`);
    await expect(summary(page)).toHaveText("All 7 steps done.", { timeout: 60_000 });

    // A reader arriving now did not see it happen: no finish, no marks.
    await page.reload();
    await expect(summary(page)).toHaveText("All 7 steps done.");
    await recordAnimations(page);
    await expect(page.getByTestId("job-success")).toBeVisible();
    await expect(page.getByTestId("job-success")).not.toHaveAttribute("data-watched");
    await page.waitForTimeout(500);
    expect(await seenAnimations(page)).toEqual([]);
  });

  test("under reduced motion it still advances, and nothing takes time to move", async ({
    page,
  }, testInfo) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    const org = watchOrg(testInfo.project.name);
    await login(page, USERS.steward);
    const jobId = await startRun(page, org);
    await page.goto(`/${org}/${DS}/runs/${jobId}`);
    await railAtRest(page);
    // Sampled through the run: every finite animation is clamped to an
    // instant, so none is ever caught running with any length to it.
    await page.evaluate(() => {
      const caught: string[] = [];
      Object.assign(window, { __motionCaught: caught });
      const tick = () => {
        for (const animation of document.getAnimations()) {
          const timing = animation.effect?.getComputedTiming();
          if (
            animation.playState === "running" &&
            timing?.iterations !== Infinity &&
            Number(timing?.duration ?? 0) > 1
          ) {
            caught.push(animation instanceof CSSAnimation ? animation.animationName : "script");
          }
        }
        requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    });
    await expect(summary(page)).toHaveText("All 7 steps done.", { timeout: 60_000 });
    await expect(page.getByTestId("job-success")).toBeVisible();
    expect(
      await page.evaluate(() => (window as unknown as { __motionCaught: string[] }).__motionCaught),
    ).toEqual([]);
  });

  // The WebKit trap the marketing site found: an element that changes type or
  // size as it updates moves a reader parked at the foot of the page. Every
  // station keeps its box, so a reader at the bottom stays where they are.
  test("a reader parked at the foot of the page stays there while the run advances", async ({
    page,
  }, testInfo) => {
    const org = watchOrg(testInfo.project.name);
    await login(page, USERS.steward);
    const jobId = await startRun(page, org);
    await page.goto(`/${org}/${DS}/runs/${jobId}`);
    await railAtRest(page);
    await page.evaluate(() => {
      window.scrollTo(0, document.documentElement.scrollHeight);
    });
    const parked = await page.evaluate(() => window.scrollY);
    // Two more steps finish while the reader sits there.
    const before = await summary(page).textContent();
    await expect(summary(page)).not.toHaveText(before ?? "", { timeout: 20_000 });
    const after = await summary(page).textContent();
    await expect(summary(page)).not.toHaveText(after ?? "", { timeout: 20_000 });
    expect(await page.evaluate(() => window.scrollY)).toBeGreaterThanOrEqual(parked - 1);
  });
});
