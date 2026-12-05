import { expect, test, type Page } from "@playwright/test";

import { DS, login, morphOrg, USERS } from "./helpers";
import { countViewTransitions, recordAnimations, seenAnimations, viewTransitions } from "./motion";

/** Start a run in the morph org, where it stays queued: active for as long as it is needed. */
async function startRun(page: Page, org: string): Promise<string> {
  const response = await page.request.post(`/api/orgs/${org}/datasets/${DS}/jobs/submit`, {
    data: {
      kind: "run_all_incremental",
      intent: `morph-${String(Date.now())}-${String(Math.random()).slice(2, 10)}`,
    },
  });
  expect(response.ok()).toBe(true);
  return ((await response.json()) as { id: string }).id;
}

// #1351. A "watch" link opens an active run into its page: the dashboard's
// strip, the runs page's card and a receipt mark the run they open
// (`runOpenLink`) and share a name with the run page's header, so that
// navigation morphs. Every other way in marks nothing, and the same named pair
// stays still. On a phone the strip's page is not prefetched until it scrolls
// into view, so its navigation suspends: that is the case #1645 found losing
// the morph when it rode on a transition type, and it must count one here.
test.describe("an active run opens into its page", () => {
  test("its strip and its card morph into the run page's header; nothing else does", async ({
    page,
  }, testInfo) => {
    test.setTimeout(60_000);
    const org = morphOrg(testInfo.project.name);
    await countViewTransitions(page);
    await login(page, USERS.steward);
    await startRun(page, org);

    // The dashboard strip, a watch link: one transition, the morph.
    await page.goto(`/${org}/${DS}/dashboard`);
    const stripLink = page.getByTestId("active-job-strip-link");
    await expect(page.getByTestId("active-job-strip")).toBeVisible();
    const runPath = await stripLink.getAttribute("href");
    expect(runPath).toMatch(/\/runs\/[^/]+$/);
    await recordAnimations(page);
    await stripLink.click();
    await expect(page).toHaveURL(runPath ?? "");
    await expect(page.getByTestId("job-header")).toBeVisible();
    await expect.poll(() => viewTransitions(page)).toBe(1);
    await expect.poll(() => seenAnimations(page)).toContain("run-morph-surface");

    // The back button carries no type. Both pages still name the pair, and
    // nothing moves.
    await page.goBack();
    await expect(page.getByTestId("active-job-strip")).toBeVisible();
    expect(await viewTransitions(page)).toBe(1);

    // The sidebar's link to Runs is untyped too, though the strip it leaves and
    // the card it arrives at carry the same name.
    await page.getByRole("link", { name: "Runs", exact: true }).first().click();
    const cardLink = page.getByTestId("active-job-link");
    await expect(cardLink).toBeVisible();
    expect(await viewTransitions(page)).toBe(1);

    // The runs page's card, the other typed way in.
    await cardLink.click();
    await expect(page.getByTestId("job-header")).toBeVisible();
    await expect.poll(() => viewTransitions(page)).toBe(2);

    // A row of the jobs table opens the same page without moving.
    await page.goBack();
    await expect(page.getByTestId("jobs-table")).toBeVisible();
    await page.getByTestId("jobs-table").getByRole("link").first().click();
    await expect(page.getByTestId("job-header")).toBeVisible();
    expect(await viewTransitions(page)).toBe(2);
  });

  test("a receipt's watch link opens its job into the run page's header", async ({
    page,
    isMobile,
  }, testInfo) => {
    test.skip(isMobile, "the inbox keys are the desktop path");
    const org = morphOrg(testInfo.project.name);
    await countViewTransitions(page);
    await login(page, USERS.steward);
    await page.goto(`/${org}/${DS}/reviews`);
    await expect(page.getByTestId("decision-panel")).toBeVisible();

    // A decision, then the job that applies it: a receipt on the compact rail.
    await page.keyboard.press("m");
    await page.getByTestId("staged-apply").click();
    const watch = page.getByTestId("receipt-job");
    await expect(watch).toBeVisible();
    await recordAnimations(page);
    await watch.click();
    await expect(page.getByTestId("job-header")).toBeVisible();
    await expect.poll(() => viewTransitions(page)).toBe(1);
    await expect.poll(() => seenAnimations(page)).toContain("run-morph-surface");
  });
});
