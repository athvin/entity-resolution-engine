import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Locator, type Page } from "@playwright/test";

import { DS, login, ORG, USERS } from "./helpers";

/**
 * The tour engine in the running app (#1405), on the throwaway two-step
 * `engine-check` tour the test fixtures register (`src/lib/tour/registry.ts`).
 *
 * Step one points at the Records entry of the navigation — the rail on a
 * desktop, the bottom tab bar on a phone — and waits for the reader to open
 * it. Step two lives on the records page and points at its search. Nothing
 * here writes: progress has no store until #1404, so the read-only fixture
 * org is safe.
 *
 * Every device project runs it, unlike the axe sweep's app screens: a phone
 * gets a different layout (a sheet across the screen's edge), so its markup is
 * not the desktop's.
 */

const coachmark = (page: Page) => page.getByTestId("tour-coachmark");

/** The rendered one of the elements carrying a `data-tour` id. */
const anchor = (page: Page, id: string) => page.locator(`[data-tour="${id}"]:visible`);

async function box(locator: Locator) {
  const found = await locator.boundingBox();
  if (!found) throw new Error("not on screen");
  return found;
}

function overlap(
  a: { x: number; y: number; width: number; height: number },
  b: { x: number; y: number; width: number; height: number },
): boolean {
  return a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;
}

test.describe("tour engine", () => {
  test("points at the navigation, and waits for the reader to open the page", async ({
    page,
    isMobile,
  }) => {
    // Two pages. Arriving at Records stalls WebKit's frames for about two
    // seconds whether or not a tour is open (the virtualised list rendering:
    // 3-4 frames in 2s straight after the navigation, ~100 once it settles,
    // measured with and without the overlay), which this journey's default
    // 30s budget did not survive on mobile-safari.
    test.setTimeout(90_000);
    await login(page, USERS.steward);
    await page.goto(`/${ORG}/${DS}/dashboard?tour=engine-check`);
    const card = coachmark(page);
    await expect(card).toHaveAttribute("data-step", "open-records");
    await expect(card).toBeVisible();
    // The link that opened it is not left in the address bar to start it again.
    await expect(page).toHaveURL(new RegExp(`/${ORG}/${DS}/dashboard$`));
    await expect(card).toBeFocused();
    await expect(page.getByRole("dialog", { name: "Records live here" })).toBeVisible();
    await expect(page.getByTestId("tour-position")).toHaveText("Step 1 of 2");
    await expect(page.getByTestId("tour-announcer")).toHaveText("Step 1 of 2: Records live here");
    // On a phone the Records tab sits in the bottom bar, so the sheet goes on top.
    await expect(card).toHaveAttribute("data-layout", isMobile ? "sheet-top" : "popover");
    expect(overlap(await box(card), await box(anchor(page, "nav-records")))).toBe(false);

    // Next waits for the reader to open Records.
    const next = page.getByTestId("tour-next");
    await expect(next).toBeDisabled();
    await expect(page.getByTestId("tour-waiting")).toHaveText("Open Records to carry on.");

    // The anchored control takes a real click with the overlay open: no
    // `force`, so Playwright's own hit test proves nothing sits on top of it.
    await anchor(page, "nav-records").click();
    await expect(page).toHaveURL(new RegExp(`/${ORG}/${DS}/records$`));
    await expect(next).toHaveText("Done — next");
    await expect(page.getByTestId("tour-waiting")).toBeHidden();
  });

  test("spotlights a control on the page and leaves it usable", async ({ page }) => {
    await login(page, USERS.steward);
    // Opened on Records, so step one's wait is already met.
    await page.goto(`/${ORG}/${DS}/records?tour=engine-check`);
    const card = coachmark(page);
    const next = page.getByTestId("tour-next");
    await expect(next).toHaveText("Done — next");
    await next.click();

    await expect(card).toHaveAttribute("data-step", "search-records");
    await expect(page.getByTestId("tour-position")).toHaveText("Step 2 of 2");
    await expect(page.getByTestId("tour-announcer")).toHaveText("Step 2 of 2: Find a record");
    // The spotlight sits over the search, and the coachmark leaves it clear.
    const search = anchor(page, "records-search");
    await expect
      .poll(async () => {
        const spot = await box(page.getByTestId("tour-spotlight"));
        const target = await box(search);
        return (
          spot.x <= target.x &&
          spot.y <= target.y &&
          spot.x + spot.width >= target.x + target.width &&
          spot.y + spot.height >= target.y + target.height
        );
      })
      .toBe(true);
    expect(overlap(await box(card), await box(search))).toBe(false);
    // The page under the spotlight stays usable: the search takes typing.
    await page.getByTestId("records-search").fill("ada");
    await expect(page.getByTestId("records-search")).toHaveValue("ada");

    await expect(next).toHaveText("Finish");
    await next.click();
    await expect(card).toBeHidden();
    await expect(page.getByTestId("tour-spotlight")).toBeHidden();
  });

  test("a step on another page navigates there and waits for its anchor", async ({ page }) => {
    await login(page, USERS.steward);
    // Resuming at step two from the dashboard.
    await page.goto(`/${ORG}/${DS}/dashboard?tour=engine-check&tour_step=search-records`);
    await expect(page).toHaveURL(new RegExp(`/${ORG}/${DS}/records$`));
    await expect(coachmark(page)).toHaveAttribute("data-step", "search-records");
    await expect(coachmark(page)).toBeVisible();
    await expect(page.getByTestId("tour-spotlight")).toBeVisible();
  });

  test("Esc exits and hands focus back", async ({ page }) => {
    await login(page, USERS.steward);
    await page.goto(`/${ORG}/${DS}/records?tour=engine-check`);
    await expect(coachmark(page)).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(coachmark(page)).toBeHidden();
    await expect(page.getByTestId("tour-announcer")).toHaveText("");
  });

  test("an unknown tour starts nothing", async ({ page }) => {
    await login(page, USERS.steward);
    await page.goto(`/${ORG}/${DS}/records?tour=no-such-tour`);
    await expect(page.getByTestId("records-list")).toBeVisible();
    await expect(page).toHaveURL(new RegExp(`/${ORG}/${DS}/records$`));
    await expect(coachmark(page)).toHaveCount(0);
  });

  test("has no serious axe violations with the overlay open", async ({ page }) => {
    // Reduced motion, as the a11y sweep does: scan the state a reduced-motion
    // reader sees, and never a frame part-way through the spotlight's move.
    await page.emulateMedia({ reducedMotion: "reduce" });
    await login(page, USERS.steward);
    await page.goto(`/${ORG}/${DS}/records?tour=engine-check`);
    await expect(page.getByTestId("records-list")).toBeVisible();
    await expect(coachmark(page)).toBeVisible();
    await expect(page.getByTestId("tour-next")).toHaveText("Done — next");
    const results = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa"]).analyze();
    const serious = results.violations.filter((violation) =>
      ["serious", "critical"].includes(violation.impact ?? ""),
    );
    expect(
      serious.map(
        (violation) =>
          `${violation.id}: ${violation.help} :: ${violation.nodes
            .map((node) => node.target.join(" "))
            .join(" | ")}`,
      ),
    ).toEqual([]);
  });

  test("its controls are 44px touch targets on a phone", async ({ page, isMobile }) => {
    test.skip(!isMobile, "the 44px floor is the phone's; desktop buttons are 36px");
    await login(page, USERS.steward);
    await page.goto(`/${ORG}/${DS}/records?tour=engine-check`);
    await expect(coachmark(page)).toBeVisible();
    for (const id of ["tour-exit", "tour-next"]) {
      expect((await box(page.getByTestId(id))).height).toBeGreaterThanOrEqual(44);
    }
  });
});
