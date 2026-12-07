import { expect, test, type Browser, type Page, type Route } from "@playwright/test";

import {
  chooseGoogleAccount,
  login,
  nextControlKey,
  openPasswordForm,
  triageOrg,
  USERS,
} from "./helpers";

/**
 * The front door (#1403): /login with Google sign-in on, /welcome (founder)
 * and /join (member) — cinematic, and held to the motion rules that make it
 * honest: every beat moves only on an event, the provisioning scene shows a
 * phase only after the status endpoint reported it, a keyboard step does not
 * move, and reduced motion sees complete posters.
 *
 * Addresses carry the device project, because the projects share one mock
 * and one database.
 */

function project(): string {
  return test.info().project.name;
}

async function arriveAsFounder(page: Page, label: string): Promise<string> {
  const email = `${label}.${project()}@founders.test`;
  await chooseGoogleAccount(page.context(), { sub: `sub-${email}`, email, name: "Dana Whitfield" });
  await page.goto("/api/auth/sso/google/start");
  await expect(page).toHaveURL(/\/welcome$/);
  return email;
}

/** Pretend the founder's workspace was accepted, without founding a real one. */
async function stubCreate(page: Page, org = "acme-ops"): Promise<void> {
  await page.route("**/api/auth/signup/workspace", (route) =>
    route.fulfill({ status: 201, json: { org, state: "provisioning" } }),
  );
}

/** Answer the status endpoint with whatever `phase()` says at the moment it is asked. */
async function stubStatus(
  page: Page,
  phase: () => string,
  org = "acme-ops",
): Promise<{ polls: () => number }> {
  let polls = 0;
  await page.route("**/api/auth/signup/status**", (route: Route) => {
    polls += 1;
    return route.fulfill({
      json: { org, phase: phase(), failed: false },
      headers: { "cache-control": "no-store" },
    });
  });
  return { polls: () => polls };
}

async function toKindBeat(page: Page, name = "Acme Ops"): Promise<void> {
  await page.getByTestId("welcome-continue").click();
  await page.getByTestId("welcome-name").fill(name);
  await page.getByTestId("welcome-name-next").click();
  await expect(page.getByTestId("welcome-card")).toHaveAttribute("data-beat", "kind");
}

/** Follow the browser’s focus order until the requested control is reached. */
async function tabTo(page: Page, testId: string): Promise<void> {
  const key = nextControlKey(page);
  for (let presses = 0; presses < 40; presses += 1) {
    const focused = await page.evaluate(
      () => document.activeElement?.getAttribute("data-testid") ?? null,
    );
    if (focused === testId) return;
    await page.keyboard.press(key);
  }
  throw new Error(`${key} never reached ${testId}`);
}

async function noHorizontalScroll(page: Page): Promise<void> {
  const { scroll, inner } = await page.evaluate(() => ({
    scroll: document.documentElement.scrollWidth,
    inner: window.innerWidth,
  }));
  expect(scroll, "the page scrolls sideways").toBeLessThanOrEqual(inner);
}

test.describe("the login door", () => {
  test("Continue with Google first; the password form one press away; the error line", async ({
    page,
  }) => {
    await page.goto("/login?error=sso_no_access");
    await expect(page.getByTestId("login-scene")).toBeVisible();
    await expect(page.getByTestId("login-headline")).toHaveText("Sign in to your workspace");
    await expect(page.getByTestId("login-error")).toHaveText(
      "there's no workspace for this Google account yet — ask your admin for an invite",
    );
    await expect(page.getByRole("link", { name: "Continue with Google" })).toHaveAttribute(
      "href",
      "/api/auth/sso/google/start",
    );
    await expect(page.getByLabel("Password")).toBeHidden();
    await openPasswordForm(page);
    await expect(page.getByTestId("login-submit")).toBeVisible();
  });

  test("intent=signup asks to create a workspace", async ({ page }) => {
    await page.goto("/login?intent=signup");
    await expect(page.getByTestId("login-headline")).toHaveText("Create your workspace");
  });

  test("the scene plays once and settles on the golden record, with Replay", async ({ page }) => {
    await page.goto("/login");
    const stage = page.locator("#login-scene-stage");
    await expect(page.getByTestId("login-scene-stage-replay")).toBeVisible();
    // It finishes rather than loops: every animation on the stage ends. The
    // scene is 4.4s; CI's WebKit can start it late, so allow it twice that.
    await expect
      .poll(
        () =>
          stage.evaluate((element) =>
            element.getAnimations({ subtree: true }).every((a) => a.playState === "finished"),
          ),
        { timeout: 10_000 },
      )
      .toBe(true);
    await page.getByTestId("login-scene-stage-replay").click();
    expect(
      await stage.evaluate((element) =>
        element.getAnimations({ subtree: true }).some((a) => a.playState === "running"),
      ),
    ).toBe(true);
  });
});

test.describe("/welcome", () => {
  test("can be completed with the keyboard alone, through to the workspace", async ({ page }) => {
    await arriveAsFounder(page, "keys");
    await tabTo(page, "welcome-continue");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("welcome-heading")).toBeFocused();
    await expect(page.getByTestId("welcome-heading")).toHaveText("Name your workspace");
    await tabTo(page, "welcome-name");
    await page.keyboard.type(`Keys ${project()}`);
    await expect(page.getByTestId("welcome-slug")).toHaveText(`dupezero.com/keys-${project()}`);
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("welcome-heading")).toHaveText("What do you deduplicate?");
    await tabTo(page, "welcome-type-person");
    await page.keyboard.press("ArrowDown");
    await expect(page.getByTestId("welcome-type-account")).toBeChecked();
    await tabTo(page, "welcome-terms");
    await page.keyboard.press("Space");
    await tabTo(page, "welcome-submit");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("welcome-ready")).toBeVisible({ timeout: 20_000 });
    await tabTo(page, "welcome-open");
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(new RegExp(`/keys-${project()}(/|$)`));
  });

  test("the provisioning scene never shows a phase before the status endpoint reports it", async ({
    page,
  }) => {
    await arriveAsFounder(page, "slow");
    await stubCreate(page);
    let phase = "registered";
    const status = await stubStatus(page, () => phase);
    await toKindBeat(page);
    await page.getByTestId("welcome-terms").check();
    await page.getByTestId("welcome-submit").click();

    await expect(page.getByTestId("welcome-piece-registered")).toHaveAttribute(
      "data-landed",
      "true",
    );
    // Storage is slow: several polls go by and the scene waits for it.
    const seen = status.polls();
    await expect.poll(() => status.polls(), { timeout: 10_000 }).toBeGreaterThanOrEqual(seen + 3);
    for (const waiting of ["provisioning", "config_ready", "dataset_ready", "keys_ready"]) {
      await expect(page.getByTestId(`welcome-piece-${waiting}`)).toHaveAttribute(
        "data-landed",
        "false",
      );
    }
    await expect(page.getByTestId("welcome-phase-provisioning")).toHaveAttribute(
      "data-done",
      "false",
    );

    // Two phases at once: both land together; nothing is queued behind.
    phase = "config_ready";
    await expect(page.getByTestId("welcome-piece-config_ready")).toHaveAttribute(
      "data-landed",
      "true",
    );
    await expect(page.getByTestId("welcome-piece-provisioning")).toHaveAttribute(
      "data-landed",
      "true",
    );
    await expect(page.getByTestId("welcome-piece-dataset_ready")).toHaveAttribute(
      "data-landed",
      "false",
    );

    phase = "active";
    await expect(page.getByTestId("welcome-ready")).toBeVisible();
    await expect(page.getByTestId("welcome-piece-active")).toHaveAttribute("data-landed", "true");
  });

  test("Back keeps what was typed", async ({ page }) => {
    await arriveAsFounder(page, "back");
    await toKindBeat(page, "Kept Name");
    await page.getByTestId("welcome-back").click();
    await expect(page.getByTestId("welcome-name")).toHaveValue("Kept Name");
  });
});

/** The admin invites `email` into the project's own mutable org. */
async function invite(browser: Browser, email: string, role: string): Promise<void> {
  const context = await browser.newContext();
  const page = await context.newPage();
  await login(page, USERS.admin);
  const response = await page.request.post(`/api/orgs/${triageOrg(project())}/members`, {
    data: { email, role },
  });
  expect(response.status()).toBe(201);
  await context.close();
}

test.describe("/join", () => {
  test("says what the role can do, and the records make room once joined", async ({
    browser,
    page,
  }) => {
    const email = `door.${project()}@new.test`;
    await invite(browser, email, "steward");
    await chooseGoogleAccount(page.context(), { sub: `sub-${email}`, email });
    await page.goto("/api/auth/sso/google/start");
    await expect(page).toHaveURL(/\/join$/);
    await expect(page.getByTestId("join-role-line")).toHaveText(
      "As a steward you can review and decide matches.",
    );
    await expect(page.getByTestId("join-scene").locator(".join-ground")).toHaveAttribute(
      "data-joined",
      "false",
    );
    await page.getByTestId("join-submit").click();
    await expect(page).toHaveURL(new RegExp(`/${triageOrg(project())}(/|$)`));
  });
});

test.describe("reduced motion", () => {
  test.use({ reducedMotion: "reduce" });

  test("nothing runs, and every poster is complete", async ({ page }) => {
    await page.goto("/login");
    await expect(page.locator(".login-scene-golden")).toBeVisible();
    const running = await page.evaluate(
      () => document.getAnimations().filter((a) => a.playState === "running").length,
    );
    expect(running).toBe(0);
    // Replay is for motion; with none, there is nothing to replay.
    await expect(page.getByTestId("login-scene-stage-replay")).toBeHidden();

    await arriveAsFounder(page, "still");
    await stubCreate(page);
    await stubStatus(page, () => "dataset_ready");
    await toKindBeat(page);
    await page.getByTestId("welcome-terms").check();
    await page.getByTestId("welcome-submit").click();
    await expect(page.getByTestId("welcome-piece-dataset_ready")).toHaveAttribute(
      "data-landed",
      "true",
    );
    expect(
      await page.evaluate(
        () => document.getAnimations().filter((a) => a.playState === "running").length,
      ),
    ).toBe(0);
  });
});

test.describe("at 390px", () => {
  test.use({ viewport: { width: 390, height: 844 } });

  test("no screen of the door scrolls sideways", async ({ page }) => {
    await page.goto("/login");
    await expect(page.getByTestId("login-card")).toBeVisible();
    await noHorizontalScroll(page);
    await openPasswordForm(page);
    await noHorizontalScroll(page);

    await arriveAsFounder(page, "narrow");
    await noHorizontalScroll(page);
    await stubCreate(page);
    await stubStatus(page, () => "keys_ready");
    await toKindBeat(page, "A workspace with a long name that fills the field");
    await noHorizontalScroll(page);
    await page.getByTestId("welcome-terms").check();
    await page.getByTestId("welcome-submit").click();
    await expect(page.getByTestId("welcome-piece-keys_ready")).toHaveAttribute(
      "data-landed",
      "true",
    );
    await noHorizontalScroll(page);

    await chooseGoogleAccount(page.context(), {
      sub: `sub-narrow-join-${project()}`,
      email: "a11y-join@acme.dev",
    });
    await page.goto("/api/auth/sso/google/start");
    await expect(page).toHaveURL(/\/join$/);
    await noHorizontalScroll(page);
  });
});

/**
 * Section baselines (#1403), both themes, never full page: the login poster,
 * each /welcome beat's poster, and /join. `animations: "disabled"` lands every
 * CSS animation on its end, which is each scene's poster by construction.
 */
for (const theme of ["light", "dark"] as const) {
  test.describe(`front door baselines, ${theme} @visual`, () => {
    test.beforeEach(async ({ page }) => {
      await page.emulateMedia({ colorScheme: theme });
      await page.addInitScript((value) => {
        localStorage.setItem("theme", value);
      }, theme);
    });

    test(`login poster (${theme}) @visual`, async ({ page }) => {
      await page.goto("/login");
      await expect(page.getByTestId("login-scene-stage-replay")).toBeVisible();
      await expect(page.getByTestId("front-door-login")).toHaveScreenshot(`login-${theme}.png`);
    });

    test(`welcome beats (${theme}) @visual`, async ({ page }) => {
      await arriveAsFounder(page, `vis-${theme}`);
      await stubCreate(page);
      let phase = "config_ready";
      await stubStatus(page, () => phase);
      const door = page.getByTestId("front-door-welcome");

      await expect(page.getByTestId("welcome-continue")).toBeEnabled();
      await expect(door).toHaveScreenshot(`welcome-identity-${theme}.png`);
      await page.getByTestId("welcome-continue").click();
      await page.getByTestId("welcome-name").fill("Acme Ops");
      await expect(door).toHaveScreenshot(`welcome-name-${theme}.png`);
      await page.getByTestId("welcome-name-next").click();
      await page.getByTestId("welcome-terms").check();
      await expect(door).toHaveScreenshot(`welcome-kind-${theme}.png`);
      await page.getByTestId("welcome-submit").click();
      await expect(page.getByTestId("welcome-piece-config_ready")).toHaveAttribute(
        "data-landed",
        "true",
      );
      await expect(door).toHaveScreenshot(`welcome-provisioning-${theme}.png`);
      phase = "active";
      await expect(page.getByTestId("welcome-ready")).toBeVisible();
      await expect(door).toHaveScreenshot(`welcome-ready-${theme}.png`);
    });

    test(`join (${theme}) @visual`, async ({ page }) => {
      // The fixture's live invite for this address (test-fixtures.ts); /join
      // only shows it, so it stays pending for the next project.
      await chooseGoogleAccount(page.context(), {
        sub: `sub-vis-join-${theme}-${project()}`,
        email: "a11y-join@acme.dev",
        name: "Jo Inn",
      });
      await page.goto("/api/auth/sso/google/start");
      await expect(page.getByTestId("join-submit")).toBeEnabled();
      await expect(page.getByTestId("front-door-join")).toHaveScreenshot(`join-${theme}.png`);
    });
  });
}
