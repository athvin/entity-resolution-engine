import { expect, test, type Page } from "@playwright/test";

import { DS, login, ORG, USERS, WATCH_DONE_JOB, watchOrg } from "./helpers";
import { recordAnimations, seenAnimations } from "./motion";

/**
 * A run you can watch (#1345): the run page's rail follows the task ledger.
 *
 * Each test starts its own run in the project's watch org, where the mock
 * advances a job one task per poll of its ledger (`WATCH_ORGS` in the mock),
 * so an eight-task run takes about nine polls to finish. Started through the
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

    await expect(summary(page)).toHaveText("All 8 steps done.", { timeout: 60_000 });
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
    await expect(summary(page)).toHaveText("All 8 steps done.", { timeout: 60_000 });

    // A reader arriving now did not see it happen: no finish, no marks.
    await page.reload();
    await expect(summary(page)).toHaveText("All 8 steps done.");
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
    await expect(summary(page)).toHaveText("All 8 steps done.", { timeout: 60_000 });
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

/**
 * The run that explains itself (#1520): what each step reported, what each
 * step does, a replay of the recorded run, and what training learned. Read
 * from the watch org's finished run, whose ledger the mock serves raw, with
 * counters, outputs and the fields the BFF must drop.
 */
test.describe("the run that explains itself", () => {
  const TRAIN_JOB = "01jm000000000000000000000a";

  test("a finished run says what each step did, at rest", async ({ page }, testInfo) => {
    await login(page, USERS.steward);
    await page.goto(`/${watchOrg(testInfo.project.name)}/${DS}/runs/${WATCH_DONE_JOB}`);
    await expect(summary(page)).toHaveText("All 8 steps done.");
    await recordAnimations(page);
    await expect(page.getByTestId("rail-result-init")).toHaveText("Full rebuild");
    await expect(page.getByTestId("rail-result-ingest")).toHaveText("2 deliveries");
    // What `finish` counted, on the step that clustered.
    await expect(page.getByTestId("rail-result-reconcile")).toHaveText(
      "3 new · 2 gained records · 1 merged",
    );
    await expect(page.getByTestId("job-success-changes")).toContainText("3 new");
    await page.waitForTimeout(400);
    expect(await seenAnimations(page)).toEqual([]);
  });

  test("a step opens to say what it does and what it did here", async ({ page }, testInfo) => {
    await login(page, USERS.steward);
    await page.goto(`/${watchOrg(testInfo.project.name)}/${DS}/runs/${WATCH_DONE_JOB}`);
    await expect(summary(page)).toHaveText("All 8 steps done.");
    const match = page.getByTestId("rail-open-match");
    await match.click();
    await expect(match).toHaveAttribute("aria-expanded", "true");
    const panel = page.getByTestId("run-step-panel");
    await expect(panel).toContainText("4 of 8 Match");
    await expect(panel).toContainText("blocking rules");
    // Its own row's stamps: the mock's match waited 48s for a machine.
    await expect(page.getByTestId("run-step-facts")).toContainText(
      "Waited 48s to start once it was ready.",
    );
    await expect(page.getByTestId("run-step-facts")).toContainText("Ran for 1m 48s.");
    await page.getByTestId("run-step-close").click();
    await expect(panel).toHaveCount(0);
    await expect(match).toHaveAttribute("aria-expanded", "false");
  });

  test("Replay plays the recorded run back and lands on the same picture", async ({
    page,
  }, testInfo) => {
    await login(page, USERS.steward);
    await page.goto(`/${watchOrg(testInfo.project.name)}/${DS}/runs/${WATCH_DONE_JOB}`);
    await expect(summary(page)).toHaveText("All 8 steps done.");
    await recordAnimations(page);
    await page.getByTestId("replay-run").click();
    await expect(page.getByTestId("replay-status")).toContainText("Replaying the recorded");
    // The rail rewinds and each station lands again as the replay reaches it.
    await expect.poll(() => seenAnimations(page)).toContain("mark-in");
    await expect.poll(() => seenAnimations(page)).toContain("rise-in");
    await expect(page.getByTestId("replay-status")).toHaveCount(0, { timeout: 15_000 });
    await expect(summary(page)).toHaveText("All 8 steps done.");
    await expect(page.getByTestId("rail-result-ingest")).toHaveText("2 deliveries");
  });

  test("under reduced motion there is no replay: the finished rail is its end", async ({
    page,
  }, testInfo) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await login(page, USERS.steward);
    await page.goto(`/${watchOrg(testInfo.project.name)}/${DS}/runs/${WATCH_DONE_JOB}`);
    await expect(summary(page)).toHaveText("All 8 steps done.");
    await expect(page.getByTestId("rail-result-ingest")).toHaveText("2 deliveries");
    await expect(page.getByTestId("replay-run")).toHaveCount(0);
  });

  test("the ledger the browser receives carries no work order or payload", async ({
    page,
  }, testInfo) => {
    await login(page, USERS.steward);
    const response = await page.request.get(
      `/api/orgs/${watchOrg(testInfo.project.name)}/datasets/${DS}/jobs/${WATCH_DONE_JOB}/tasks`,
    );
    expect(response.ok()).toBe(true);
    const body = (await response.json()) as { tasks: Record<string, unknown>[] };
    expect(body.tasks.length).toBe(8);
    for (const task of body.tasks) {
      for (const dropped of ["input", "output", "counters", "pod_name"]) {
        expect(Object.keys(task)).not.toContain(dropped);
      }
    }
    expect(body.tasks.find((task) => task.task_id === "ingest")?.facts).toEqual({ deliveries: 2 });
  });

  test("a finished training job says what it learned", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/runs/${TRAIN_JOB}`);
    await expect(summary(page)).toHaveText("All 3 steps done.");
    await expect(page.getByTestId("rail-result-train")).toHaveText("Converged");
    const card = page.getByTestId("training-result");
    await expect(card).toContainText("Converged.");
    await expect(card).toContainText("It used 24 of your labels.");
    await expect(page.getByTestId("training-field-email")).toContainText("22.3 bits");
    await expect(page.getByTestId("training-defaulted")).toContainText("family_name / exact");
    await expect(page.getByTestId("training-models-link")).toHaveAttribute(
      "href",
      `/${ORG}/${DS}/settings/models`,
    );
  });
});

// #1523: the list behind the clustering station's line. The watch org's
// finished run reports 3 created, 2 member_added and 1 merged, and its events
// read back as sentences, each linking to the entity it changed.
test.describe("what a run changed", () => {
  test("lists the run's entity changes by kind, each linked to its record", async ({
    page,
  }, testInfo) => {
    const org = watchOrg(testInfo.project.name);
    await login(page, USERS.steward);
    await page.goto(`/${org}/${DS}/runs/${WATCH_DONE_JOB}`);
    const card = page.getByTestId("run-changes");
    await expect(card).toBeVisible();
    await expect(page.getByTestId("run-changes-all")).toContainText("6");
    await expect(page.getByTestId("run-changes-created")).toContainText("New 3");
    const list = page.getByTestId("run-changes-list");
    await expect(list.locator("li")).toHaveCount(6);
    await expect(list).toContainText("Created with crm:7 and billing:7");
    await expect(list.getByRole("link").first()).toHaveAttribute("href", /\/records\//);

    await page.getByTestId("run-changes-merged").click();
    await expect(page.getByTestId("run-changes-merged")).toHaveAttribute("aria-pressed", "true");
    await expect(list.locator("li")).toHaveCount(1);
    await expect(list).toContainText("merged into");
  });
});
