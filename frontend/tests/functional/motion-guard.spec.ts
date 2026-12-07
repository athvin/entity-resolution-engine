import { expect, test, type Page } from "@playwright/test";

import {
  chooseGoogleAccount,
  DS,
  framesSettled,
  login,
  ORG,
  trackRecordPairReads,
  triageOrg,
  USERS,
} from "./helpers";
import {
  animationsSettled,
  countViewTransitions,
  recordAnimations,
  seenAnimations,
  viewTransitions,
} from "./motion";

/**
 * The keyboard paths start no motion (#1344).
 *
 * motion.md's frequency gate makes this a rule, not a taste: a keyboard
 * shortcut is pressed hundreds of times a day, and "a keyboard-initiated
 * action is a disqualifier". The inbox's j/k/m/n/x and the ⌘K palette are the
 * two such surfaces. Every later child of #1343 adds motion somewhere near
 * them: a band scale beside the verdict buttons, receipts that follow a job,
 * and a view-transition morph into the run page. This spec is what keeps any of
 * that from leaking onto a key press.
 *
 * Desktop only, because that is where the keys are; phones triage by swipe,
 * which is a gesture and is allowed to move.
 */

/**
 * The house's loading indicators: a skeleton's sheen, the `Working` dots and a
 * spinner. They say "waiting for data" rather than animating a change, so ⌘K's
 * search, which really does wait on a read, is not charged for one. Anything
 * else is, `pulse` included, which is off the house scale.
 *
 * The inbox's keys used to need the same pass: j onto a pair whose records
 * were not loaded yet showed the field grid's skeleton for the fetch. The
 * cursor's neighbours are now prefetched (#1357), so its test excuses nothing.
 */
const LOADING_INDICATORS = new Set(["sheen", "working", "spin"]);

/** The animations an action started, less the loading indicators it revealed. */
async function motionStarted(page: Page): Promise<string[]> {
  return (await seenAnimations(page)).filter((name) => !LOADING_INDICATORS.has(name));
}

/**
 * The active review's row id, which is what each verdict or cursor key changes.
 * The id and not the row's text: the text also changes when the row's names
 * land, which would read here as a cursor move that never happened.
 */
const activeReview = (page: Page) =>
  page.getByTestId("review-list").locator("[aria-current=true]").getAttribute("data-testid");

test.describe("keyboard paths start no motion", () => {
  test.skip(({ isMobile }) => isMobile, "the keyboard paths are the desktop surface");

  // A detector breaks by noticing nothing, which reads exactly like a clean
  // pass. So the instruments are proved here, on this browser, before the two
  // tests below are allowed to mean anything.
  test("the instruments notice an animation and a view transition", async ({ page }) => {
    await countViewTransitions(page);
    await login(page, USERS.steward);
    await page.goto(`/${ORG}/${DS}/dashboard`);
    await expect(page.getByTestId("dashboard")).toBeVisible();
    await animationsSettled(page);
    await recordAnimations(page);
    await page.evaluate(() => {
      const probe = document.createElement("div");
      probe.className = "animate-rise-in";
      probe.textContent = "probe";
      document.body.append(probe);
    });
    await expect.poll(() => seenAnimations(page)).toContain("rise-in");
    await page.evaluate(() => document.startViewTransition(() => undefined).finished);
    expect(await viewTransitions(page)).toBe(1);
  });

  test("the inbox's j, k, m, n and x move nothing", async ({ page }, testInfo) => {
    await countViewTransitions(page);
    const pairs = trackRecordPairReads(page);
    await login(page, USERS.steward);
    // The project's own writable queue: m, n and x resolve for real.
    await page.goto(`/${triageOrg(testInfo.project.name)}/${DS}/reviews`);
    await expect(page.getByTestId("decision-panel")).toBeVisible();
    await pairs.settled();
    await animationsSettled(page);
    await recordAnimations(page);
    for (const key of ["j", "k", "m", "n", "x"]) {
      const before = await activeReview(page);
      await page.keyboard.press(key);
      // Every one of these keys moves the cursor: j and k by a row, and a
      // verdict by resolving the active review out of the list.
      await expect.poll(() => activeReview(page)).not.toBe(before);
      await framesSettled(page);
      // The next neighbours' prefetch lands before the next key, as it would
      // between two key presses a person makes.
      await pairs.settled();
    }
    // Nothing excused, not even a skeleton's sheen: every key landed on a
    // pair whose records were already there (#1357).
    expect(await seenAnimations(page)).toEqual([]);
    expect(await viewTransitions(page)).toBe(0);
  });

  test("⌘K opens, filters and navigates with nothing moving", async ({ page }) => {
    await countViewTransitions(page);
    await login(page, USERS.steward);
    // From the records list, which has no entrance of its own: the dashboard's
    // active-job strip rises in whenever its query lands, and a strip landing
    // inside the window would be charged to ⌘K. The idle network is what says
    // every query on the page has landed.
    await page.goto(`/${ORG}/${DS}/records`);
    await expect(page.getByTestId("records-list")).toBeVisible();
    await page.waitForLoadState("networkidle");
    await animationsSettled(page);
    await recordAnimations(page);
    await page.keyboard.press("ControlOrMeta+k");
    const input = page.getByPlaceholder("Search records, pages, commands…");
    await expect(input).toBeVisible();
    // "insights" names one page and no command, so Enter has one place to go.
    await input.pressSequentially("insights");
    await framesSettled(page);
    // The palette opening and filtering: nothing moved.
    expect(await motionStarted(page)).toEqual([]);
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(new RegExp(`/${ORG}/${DS}/insights$`));
    // The navigation itself: no transition. (What the destination page does
    // once it has loaded its own data is that page's business, and the
    // seen-while-watching rule's, not this spec's.)
    expect(await viewTransitions(page)).toBe(0);
  });

  // A tour's spotlight moves between anchors (#1405), and is held to the same
  // gate: ← and → step the tour from the keyboard, so they move nothing. A
  // pointer press on Next does move it, and that is checked first, on the same
  // page, so the recorder is known to see this animation before its absence
  // is allowed to mean anything.
  test("a tour's ← and → step it with nothing moving", async ({ page }) => {
    await countViewTransitions(page);
    await login(page, USERS.steward);
    // From the records list, which is calm (see ⌘K above). The tour's first
    // step waits for Records to be open, which it already is.
    await page.goto(`/${ORG}/${DS}/records?tour=engine-check`);
    const coachmark = page.getByTestId("tour-coachmark");
    await expect(coachmark).toHaveAttribute("data-step", "open-records");
    await expect(page.getByTestId("records-list")).toBeVisible();
    await page.waitForLoadState("networkidle");
    await animationsSettled(page);

    await recordAnimations(page);
    await page.getByTestId("tour-next").click();
    await expect(coachmark).toHaveAttribute("data-step", "search-records");
    await expect.poll(() => seenAnimations(page)).toContain("script:tour-spotlight");
    await animationsSettled(page);

    await recordAnimations(page);
    await expect(coachmark).toBeFocused();
    await page.keyboard.press("ArrowLeft");
    await expect(coachmark).toHaveAttribute("data-step", "open-records");
    await page.keyboard.press("ArrowRight");
    await expect(coachmark).toHaveAttribute("data-step", "search-records");
    await framesSettled(page);
    expect(await motionStarted(page)).toEqual([]);
    expect(await viewTransitions(page)).toBe(0);
  });

  // The run page's header is one end of a named morph (#1351), so this is the
  // case that could go wrong: only a typed "watch" link may start it. A row of
  // the jobs table and the back button carry no type, and must open and leave
  // that page with nothing moving.
  test("a jobs-table row and the back button open and leave a run page with nothing moving", async ({
    page,
  }) => {
    await countViewTransitions(page);
    await login(page, USERS.steward);
    await page.goto(`/${ORG}/${DS}/runs`);
    const table = page.getByTestId("jobs-table");
    await expect(table).toBeVisible();
    await table.getByRole("link").first().click();
    await expect(page.getByTestId("job-header")).toBeVisible();
    expect(await viewTransitions(page)).toBe(0);
    await page.goBack();
    await expect(table).toBeVisible();
    expect(await viewTransitions(page)).toBe(0);
  });

  // /welcome's beats (#1403): a beat taken with the pointer slides in; the
  // same beats taken with Enter and Space change without moving. The pointer
  // pass is the instrument's proof on this page, so the keyboard pass's empty
  // list means something.
  async function arriveAsFounder(page: Page, label: string): Promise<void> {
    const email = `${label}.${test.info().project.name}@founders.test`;
    await chooseGoogleAccount(page.context(), { sub: `sub-${email}`, email });
    await page.goto("/api/auth/sso/google/start");
    await expect(page.getByTestId("welcome-continue")).toBeEnabled();
    await animationsSettled(page);
  }

  test("a /welcome beat taken with the pointer slides in (the instrument works here)", async ({
    page,
  }) => {
    await arriveAsFounder(page, "motion-pointer");
    await recordAnimations(page);
    await page.getByTestId("welcome-continue").click();
    await expect(page.getByTestId("welcome-name")).toBeVisible();
    await expect.poll(() => motionStarted(page)).toContain("welcome-beat");
  });

  test("/welcome's beats taken with the keyboard move nothing", async ({ page }) => {
    await arriveAsFounder(page, "motion-keys");
    await recordAnimations(page);
    await page.getByTestId("welcome-continue").focus();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("welcome-heading")).toHaveText("Name your workspace");
    await page.getByTestId("welcome-name").focus();
    await page.keyboard.type("Still Ops");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("welcome-heading")).toHaveText("What do you deduplicate?");
    await page.getByTestId("welcome-type-person").focus();
    await page.keyboard.press("ArrowDown");
    await page.getByTestId("welcome-back").focus();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("welcome-heading")).toHaveText("Name your workspace");
    await framesSettled(page);
    expect(await motionStarted(page)).toEqual([]);
  });
});
