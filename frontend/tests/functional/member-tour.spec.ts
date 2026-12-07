import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Browser, type Page, type Request } from "@playwright/test";

import { chooseGoogleAccount, DS, login, ORG, triageOrg, USERS, wizardOrg } from "./helpers";

/**
 * The member tour, "find your way" (#1407), over a workspace's real data.
 *
 * The role lists run on `acme-dev` as its fixture viewer, steward and admin,
 * opened by link (`?tour=member`), as Help does. Nothing here decides a review
 * or edits anything: the tour is read-only, and that is part of what is
 * asserted. The stored-state cases arrive as new members through Join.
 */

const PROJECT_TAG: Record<string, string> = {
  "desktop-chromium": "dc",
  "mobile-safari": "ms",
  "mobile-chrome": "mc",
};

function attempt(): string {
  const { project, retry, repeatEachIndex } = test.info();
  return `${PROJECT_TAG[project.name] ?? "x"}${String(retry)}${String(repeatEachIndex)}`;
}

const coachmark = (page: Page) => page.getByTestId("tour-coachmark");

async function axeClean(page: Page, where: string): Promise<void> {
  const results = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa"]).analyze();
  const serious = results.violations.filter((violation) =>
    ["serious", "critical"].includes(violation.impact ?? ""),
  );
  expect(serious.map((violation) => `${where} — ${violation.id}: ${violation.help}`)).toEqual([]);
}

/** Every request that would change the workspace's own data. */
function workspaceWrites(page: Page): Request[] {
  const writes: Request[] = [];
  page.on("request", (request) => {
    const path = new URL(request.url()).pathname;
    if (request.method() !== "GET" && (path.startsWith("/api/orgs/") || path.startsWith("/v1/"))) {
      writes.push(request);
    }
  });
  return writes;
}

/** Walk the tour to its end, Next after Next, and say which steps it showed. */
async function walk(
  page: Page,
  options: { keyboard?: boolean; check?: (step: string) => Promise<void> } = {},
): Promise<string[]> {
  const seen: string[] = [];
  for (;;) {
    await expect(coachmark(page)).toBeVisible();
    await expect(coachmark(page)).not.toHaveClass(/invisible/);
    const step = (await coachmark(page).getAttribute("data-step")) ?? "";
    if (seen.at(-1) === step) continue;
    seen.push(step);
    await options.check?.(step);
    if (step === "done") {
      await page.getByTestId("tour-next").click();
      await expect(coachmark(page)).toHaveCount(0);
      return seen;
    }
    if (options.keyboard) {
      await expect(coachmark(page)).toBeFocused();
      await page.keyboard.press("ArrowRight");
    } else {
      await page.getByTestId("tour-next").click();
    }
    await expect(coachmark(page)).not.toHaveAttribute("data-step", step);
  }
}

test.describe("the member tour on a real workspace", () => {
  test("a viewer sees steps 1, 2, 3, 5 and 7, and the tour sends no write", async ({ page }) => {
    test.setTimeout(120_000);
    const writes = workspaceWrites(page);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/dashboard?tour=member`);
    expect(await walk(page, { keyboard: true })).toEqual([
      "workspace",
      "golden-record",
      "duplicates",
      "runs",
      "who-to-ask",
      "done",
    ]);
    expect(writes.map((request) => `${request.method()} ${request.url()}`)).toEqual([]);
  });

  test("a steward sees steps 1 to 5 and 7, and the queue is theirs to use", async ({ page }) => {
    test.setTimeout(120_000);
    const writes = workspaceWrites(page);
    await login(page, USERS.steward);
    await page.goto(`/${ORG}/${DS}/dashboard?tour=member`);
    expect(
      await walk(page, {
        check: async (step) => {
          if (step !== "review") return;
          // Pointed at a real pending pair (the decision panel, or on a phone
          // the swipe card), and Next does not wait for a decision: the tour
          // never makes one for them, or makes them make one.
          await expect(page.locator('[data-tour="review-decision"]:visible')).toHaveCount(1);
          await expect(page.getByTestId("tour-missing")).toHaveCount(0);
          await expect(page.getByTestId("tour-next")).toBeEnabled();
        },
      }),
    ).toEqual(["workspace", "golden-record", "duplicates", "review", "runs", "who-to-ask", "done"]);
    expect(writes).toEqual([]);
  });

  test("an admin sees all seven, with the admins named, and axe has nothing serious at any", async ({
    page,
    isMobile,
  }) => {
    test.skip(isMobile, "one axe pass per step, on the desktop DOM");
    test.setTimeout(180_000);
    const writes = workspaceWrites(page);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await login(page, USERS.admin);
    await page.goto(`/${ORG}/${DS}/dashboard?tour=member`);
    expect(
      await walk(page, {
        check: async (step) => {
          if (step === "workspace") {
            await expect(coachmark(page).getByRole("heading")).toHaveText(
              "This is Acme (dev)'s workspace",
            );
          }
          if (step === "golden-record") {
            await expect(page).toHaveURL(new RegExp(`/${ORG}/${DS}/records/[^/]+$`));
          }
          if (step === "duplicates") {
            // Opened on the largest group alone, through the filter bar's own
            // member filter, which the reader can clear.
            await expect(page).toHaveURL(new RegExp(`/${ORG}/${DS}/duplicates\\?member=`));
            await expect(page.locator('[data-tour="duplicate-group"]')).toHaveCount(1);
          }
          if (step === "who-to-ask") {
            await expect(coachmark(page)).toContainText("Ada Admin is the admin here");
          }
          await axeClean(page, step);
        },
      }),
    ).toEqual([
      "workspace",
      "golden-record",
      "duplicates",
      "review",
      "runs",
      "admin-tools",
      "who-to-ask",
      "done",
    ]);
    // Pointed at, never edited: not one write, and no dataset made.
    expect(writes).toEqual([]);
  });
});

/** A new founder, so the workspace is empty: no records, reviews or runs. */
async function emptyWorkspace(page: Page): Promise<string> {
  const email = `empty.${attempt()}@member-tour.test`;
  await chooseGoogleAccount(page.context(), { sub: `sub-${email}`, email, name: "Empty" });
  await page.goto("/api/auth/sso/google/start");
  await expect(page).toHaveURL(/\/welcome$/);
  const response = await page.request.post("/api/auth/signup/workspace", {
    data: {
      display_name: `Member empty ${attempt()}`,
      entity_type: "person",
      terms_accepted: true,
    },
  });
  expect(response.status()).toBe(201);
  return ((await response.json()) as { org: string }).org;
}

test.describe("the member tour on an empty workspace", () => {
  test("shows the empty queue in its own words, and leaves out the screens with nothing on them", async ({
    page,
  }) => {
    test.setTimeout(120_000);
    const org = await emptyWorkspace(page);
    await page.goto(`/${org}/${DS}/dashboard?tour=member`);
    const steps = await walk(page, {
      check: async (step) => {
        if (step !== "review") return;
        await expect(page.getByTestId("inbox-empty")).toBeVisible();
        await expect(coachmark(page)).toContainText("When pairs need a human, they'll appear here");
        await axeClean(page, "review, empty");
      },
    });
    // No golden records, no groups and no runs: those steps are left out,
    // not shown empty.
    expect(steps).toEqual(["workspace", "review", "admin-tools", "who-to-ask", "done"]);
  });
});

async function invite(browser: Browser, org: string, email: string): Promise<void> {
  const context = await browser.newContext();
  const admin = await context.newPage();
  await login(admin, USERS.admin);
  const response = await admin.request.post(`/api/orgs/${org}/members`, {
    data: { email, role: "viewer" },
  });
  expect(response.status()).toBe(201);
  await context.close();
}

test.describe("the member tour, stored", () => {
  test("finishing it records the member's own row in that workspace, and no other", async ({
    browser,
    page,
  }) => {
    test.setTimeout(150_000);
    const first = triageOrg(test.info().project.name);
    const second = wizardOrg(test.info().project.name);
    const email = `finisher.${attempt()}@member-tour.test`;
    await invite(browser, first, email);
    await invite(browser, second, email);
    await chooseGoogleAccount(page.context(), { sub: `sub-${email}`, email, name: "Finisher" });
    await page.goto("/api/auth/sso/google/start");
    await expect(page).toHaveURL(/\/join$/);
    await page.getByTestId("join-submit").click();
    await expect(page).toHaveURL(new RegExp(`/${first}(/|$)`));

    await page.getByTestId("tour-offer-start").click();
    await walk(page);
    const read = async (org: string) =>
      (
        (await (await page.request.get(`/api/me/onboarding?org=${org}`)).json()) as {
          onboarding: { kind: string; completedAt: string | null } | null;
        }
      ).onboarding;
    await expect.poll(async () => (await read(first))?.completedAt).toBeTruthy();
    expect(await read(first)).toMatchObject({ kind: "member" });
    expect(await read(second)).toMatchObject({ kind: "member", completedAt: null });
  });
});
