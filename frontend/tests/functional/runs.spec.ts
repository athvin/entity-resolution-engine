import { expect, test } from "@playwright/test";

import { DS, login, ORG, ORG_MUTABLE, USERS, WATCH_DONE_JOB, watchOrg } from "./helpers";

const RUNNING_JOB = "01jm000000000000000000000c";
const FAILED_JOB = "01jm000000000000000000000b";
const MUTABLE_RUNNING = "01jmmutable00000000000000m1";
const MUTABLE_FAILED = "01jmmutable00000000000000m2";

test.describe("runs monitor", () => {
  test("shows the active job, the ledger and run history", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/runs`);
    await expect(page.getByTestId("active-job-link")).toContainText("Incremental run");
    await expect(page.getByTestId("jobs-table")).toContainText("transient_io");
    await expect(page.getByTestId("runs-table")).toContainText("incremental");
    await expect(page.getByTestId("runs-table")).toContainText("72s");
    // PR 1.5b: the per-run auto-merge count column.
    await expect(page.getByTestId("runs-table")).toContainText("Auto-merged");
    await expect(page.getByTestId("runs-table")).toContainText("148");
  });

  test("the active job's progress never runs under its Watch label", async ({ page }) => {
    await page.setViewportSize({ width: 320, height: 720 });
    await login(page, USERS.viewer);
    for (const [path, strip] of [
      ["runs", "active-job-link"],
      ["dashboard", "active-job-strip-link"],
    ] as const) {
      await page.goto(`/${ORG}/${DS}/${path}`);
      const link = page.getByTestId(strip);
      // The marks themselves: they never shrink, so they are what overlapped.
      const marks = link.getByTestId("compact-rail").locator("> span").first();
      await expect(marks).toBeVisible();
      const rail = await marks.boundingBox();
      const watch = await link.getByText("Watch", { exact: true }).boundingBox();
      if (!rail || !watch) throw new Error(`nothing to measure on ${path}`);
      const apart = watch.x >= rail.x + rail.width || watch.y + watch.height <= rail.y;
      expect(apart, `${path}: Watch overlaps the progress marks`).toBe(true);
    }
  });

  test("job detail shows the stage state and the failure disposition", async ({ page }) => {
    await login(page, USERS.steward);
    await page.goto(`/${ORG}/${DS}/runs/${FAILED_JOB}`);
    await expect(page.getByTestId("job-error")).toContainText("transient_io");
    await expect(page.getByTestId("job-error")).toContainText("Attempt 3 of 3");
    await expect(page.getByTestId("job-resume")).toBeVisible();
    await page.goto(`/${ORG}/${DS}/runs/${RUNNING_JOB}`);
    // The steps come from the task ledger (#1345). This card used to read
    // `job.progress`, which er-server never produces, so against a real
    // backend it said "Waiting for the first stage heartbeat…" for the life of
    // every run; this assertion pinned that. The mock's running fixture is two
    // tasks in, and the rail says so.
    await expect(page.getByTestId("rail-summary")).toHaveText(
      "2 of 8 steps done. Standardize: running.",
    );
    await expect(page.getByTestId("job-cancel")).toBeVisible();
  });

  test("viewers see runs but no steward controls", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/runs`);
    // Run-now is a steward action: absent for viewers, never a dead button.
    await expect(page.getByTestId("run-now")).toHaveCount(0);
    await page.goto(`/${ORG}/${DS}/runs/${FAILED_JOB}`);
    await expect(page.getByTestId("job-error")).toBeVisible();
    await expect(page.getByTestId("job-resume")).toHaveCount(0);
    await page.goto(`/${ORG}/${DS}/runs/${RUNNING_JOB}`);
    await expect(page.getByTestId("job-cancel")).toHaveCount(0);
  });

  test("a steward starts a run now and lands on its job", async ({ page, isMobile }) => {
    test.skip(isMobile, "state-mutating flow runs once, on the desktop project");
    await login(page, USERS.steward);
    // selectall-dev has no job in flight, so the button is live.
    await page.goto("/selectall-dev/default/runs");
    await expect(page.getByTestId("run-now")).toBeEnabled();

    // The caret exposes the other kinds; incremental is the default click.
    await page.getByTestId("run-now-more").click();
    await expect(page.getByTestId("run-now-menu")).toContainText("Full re-resolution");
    await page.getByTestId("run-kind-run_all_full").click();

    await page.waitForURL(/\/runs\/[^/]+$/);
    await expect(page.getByTestId("job-detail")).toContainText("Full re-resolution");
  });

  test("run-now is blocked while a job is already in flight", async ({ page }) => {
    await login(page, USERS.steward);
    // acme-dev's fixture holds a running job — one writer per org, so the
    // button says so instead of queueing a second.
    await page.goto(`/${ORG}/${DS}/runs`);
    await expect(page.getByTestId("run-now")).toBeDisabled();
    await expect(page.getByTestId("run-now")).toHaveAttribute(
      "title",
      /already has one in flight|already in flight/,
    );
  });

  test("a steward cancels and resumes jobs", async ({ page, isMobile }) => {
    test.skip(isMobile, "state-mutating flow runs once, on the desktop project");
    await login(page, USERS.steward);
    await page.goto(`/${ORG_MUTABLE}/${DS}/runs/${MUTABLE_RUNNING}`);
    await page.getByTestId("job-cancel").click();
    await expect(page.getByTestId("job-detail").getByText("canceled").first()).toBeVisible();

    await page.goto(`/${ORG_MUTABLE}/${DS}/runs/${MUTABLE_FAILED}`);
    await page.getByTestId("job-resume").click();
    await expect(page.getByTestId("job-detail").getByText("queued").first()).toBeVisible();
  });

  // The run page at rest in its two settled states (#1345). Neither moves on
  // load (motion.md, "Seen while watching"), so neither can be caught mid-way.
  test("finished run detail visual baseline @visual", async ({ page }, testInfo) => {
    await login(page, USERS.steward);
    await page.goto(`/${watchOrg(testInfo.project.name)}/${DS}/runs/${WATCH_DONE_JOB}`);
    await expect(page.getByTestId("rail-summary")).toHaveText("All 8 steps done.");
    await expect(page.getByTestId("job-success")).toBeVisible();
    await expect(page).toHaveScreenshot("run-detail-finished.png", { fullPage: true });
  });

  test("failed run detail visual baseline @visual", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/runs/${FAILED_JOB}`);
    await expect(page.getByTestId("rail-summary")).toHaveText(
      "Stopped at publish. Failed: transient io.",
    );
    await expect(page.getByTestId("job-error")).toBeVisible();
    await expect(page).toHaveScreenshot("run-detail-failed.png", { fullPage: true });
  });

  test("runs page visual baseline @visual", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/runs`);
    await expect(page.getByTestId("runs-table")).toContainText("72s");
    await expect(page).toHaveScreenshot("runs.png", { fullPage: true });
  });
});
