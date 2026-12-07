import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Browser, type Page } from "@playwright/test";

import { chooseGoogleAccount, DS, login, ORG, triageOrg, USERS, wizardOrg } from "./helpers";

/**
 * First-run state and the tour offer (#1404), end to end: a founder and a
 * member each arrive through the real paths (#1720's founder path, #1400's
 * Join), and their first landing offers the tour for the situation they are
 * in. The state is the server's, per user per workspace.
 *
 * Every person here is new and unique to the device project, because the
 * projects share one mock and one database. The arrival steps go through the
 * BFF's own routes where #1403 is restyling the screens around them, so this
 * spec tests what is stored and offered, not that markup.
 *
 * A founder's Start runs the founder tour (#1406, founder-tour.spec.ts) and a
 * member's the member tour (#1407, member-tour.spec.ts); this spec is about
 * the offer and the stored state, not the tours' contents.
 */

function project(): string {
  return test.info().project.name;
}

/** Unique to the project and to the attempt (a CI retry, or a local
 * `--repeat-each`): one that reused an address would find that person
 * already a member, and fail on that rather than on the journey. */
function attempt(): string {
  const { retry, repeatEachIndex } = test.info();
  return `${project()}.r${String(retry)}.e${String(repeatEachIndex)}`;
}

function address(label: string): string {
  return `${label}.${attempt()}@first-run.test`;
}

interface Read {
  onboarding: {
    kind: string;
    offeredAt: string | null;
    startedAt: string | null;
    completedAt: string | null;
    dismissedAt: string | null;
    lastStep: string | null;
  } | null;
  workspace: string;
}

async function stateIn(page: Page, org: string): Promise<Read> {
  const response = await page.request.get(`/api/me/onboarding?org=${org}`);
  expect(response.ok()).toBe(true);
  return (await response.json()) as Read;
}

/** A new founder, through Google and the founder path's own route. */
async function found(page: Page, label: string): Promise<{ org: string; name: string }> {
  const email = address(label);
  await chooseGoogleAccount(page.context(), { sub: `sub-${email}`, email, name: label });
  await page.goto("/api/auth/sso/google/start");
  await expect(page).toHaveURL(/\/welcome$/);
  const name = `Tour ${label} ${attempt()}`;
  const response = await page.request.post("/api/auth/signup/workspace", {
    data: { display_name: name, entity_type: "person", terms_accepted: true },
  });
  expect(response.status()).toBe(201);
  const { org } = (await response.json()) as { org: string };
  return { org, name };
}

/** The fixture admin invites `email` into `org`. */
async function invite(browser: Browser, org: string, email: string): Promise<void> {
  const context = await browser.newContext();
  const page = await context.newPage();
  await login(page, USERS.admin);
  const response = await page.request.post(`/api/orgs/${org}/members`, {
    data: { email, role: "viewer" },
  });
  expect(response.status()).toBe(201);
  await context.close();
}

/** A new member of every org in `orgs`, through Google and Join. Lands in the first. */
async function join(browser: Browser, page: Page, label: string, orgs: string[]): Promise<void> {
  const email = address(label);
  for (const org of orgs) await invite(browser, org, email);
  await chooseGoogleAccount(page.context(), { sub: `sub-${email}`, email, name: label });
  await page.goto("/api/auth/sso/google/start");
  await expect(page).toHaveURL(/\/join$/);
  await page.getByTestId("join-submit").click();
  await expect(page).toHaveURL(new RegExp(`/${orgs[0] ?? ""}(/|$)`));
}

const offer = (page: Page) => page.getByTestId("tour-offer");
const coachmark = (page: Page) => page.getByTestId("tour-coachmark");

test.describe("the first-run offer", () => {
  test("a founder's first landing offers the founder tour, and Start runs it", async ({ page }) => {
    test.setTimeout(90_000);
    const { org, name } = await found(page, "founder");
    await page.goto(`/${org}`);
    await expect(offer(page)).toBeVisible();
    await expect(offer(page)).toHaveAttribute("data-kind", "founder");
    await expect(offer(page).getByRole("heading")).toHaveText(
      `Welcome to ${name}. Take the 3-minute tour?`,
    );
    // Shown once is recorded once, by the server's clock.
    await expect.poll(async () => (await stateIn(page, org)).onboarding?.offeredAt).toBeTruthy();

    await page.getByTestId("tour-offer-start").click();
    await expect(offer(page)).toHaveCount(0);
    await expect(coachmark(page)).toBeVisible();
    await expect(coachmark(page)).toHaveAttribute("data-step", "workspace");
    await expect.poll(async () => (await stateIn(page, org)).onboarding?.startedAt).toBeTruthy();
  });

  test("a member's first landing names the workspace, and Skip holds on another browser", async ({
    browser,
    page,
  }) => {
    test.setTimeout(90_000);
    const org = triageOrg(project());
    await join(browser, page, "skipper", [org]);
    await expect(offer(page)).toBeVisible();
    await expect(offer(page)).toHaveAttribute("data-kind", "member");
    await expect(offer(page).getByRole("heading")).toHaveText(
      `New to Mutable (${org})'s workspace? Take a 2-minute look around.`,
    );

    await page.getByTestId("tour-offer-skip").click();
    await expect(offer(page)).toHaveCount(0);
    await expect.poll(async () => (await stateIn(page, org)).onboarding?.dismissedAt).toBeTruthy();

    // The state is the server's, so a second browser with no shared storage
    // is not offered it either.
    const elsewhere = await browser.newContext();
    const second = await elsewhere.newPage();
    const email = address("skipper");
    await chooseGoogleAccount(elsewhere, { sub: `sub-${email}`, email, name: "skipper" });
    // One navigation, straight back to the workspace, so the shell's read in
    // this browser is the only one and nothing navigates away from it.
    const read = second.waitForResponse((response) =>
      response.url().includes(`/api/me/onboarding?org=${org}`),
    );
    await second.goto(
      `/api/auth/sso/google/start?next=${encodeURIComponent(`/${org}/${DS}/dashboard`)}`,
    );
    expect(((await (await read).json()) as Read).onboarding?.dismissedAt).toBeTruthy();
    await expect(second.getByTestId("dashboard")).toBeVisible();
    await expect(offer(second)).toHaveCount(0);
    await elsewhere.close();
  });

  test("leaving the tour part-way offers to resume it at that step", async ({ browser, page }) => {
    test.setTimeout(90_000);
    const org = triageOrg(project());
    await join(browser, page, "resumer", [org]);
    await page.getByTestId("tour-offer-start").click();
    // The member tour (#1407); its second step depends on what this
    // workspace holds, so it is read rather than named.
    await expect(coachmark(page)).toHaveAttribute("data-step", "workspace");
    await page.getByTestId("tour-next").click();
    await expect(coachmark(page)).not.toHaveAttribute("data-step", "workspace");
    const left = (await coachmark(page).getAttribute("data-step")) ?? "";
    await page.getByTestId("tour-exit").click();
    await expect(coachmark(page)).toHaveCount(0);
    // Leaving does not bring the card straight back.
    await expect(offer(page)).toHaveCount(0);
    await expect.poll(async () => (await stateIn(page, org)).onboarding?.lastStep).toBe(left);

    await page.reload();
    await expect(offer(page).getByRole("heading")).toHaveText(`Pick up the Mutable (${org}) tour?`);
    await page.getByTestId("tour-offer-start").click();
    await expect(coachmark(page)).toHaveAttribute("data-step", left);
  });

  test("each workspace keeps its own first-run state", async ({ browser, page }) => {
    test.setTimeout(90_000);
    const first = triageOrg(project());
    const second = wizardOrg(project());
    await join(browser, page, "twice", [first, second]);
    await expect(offer(page)).toBeVisible();
    await page.getByTestId("tour-offer-skip").press("Enter");
    await expect(offer(page)).toHaveCount(0);
    await expect
      .poll(async () => (await stateIn(page, first)).onboarding?.dismissedAt)
      .toBeTruthy();

    await page.goto(`/${second}`);
    await expect(offer(page)).toBeVisible();
    expect((await stateIn(page, second)).onboarding).toMatchObject({
      kind: "member",
      dismissedAt: null,
    });
  });

  test("someone whose membership predates first-run state is offered nothing", async ({ page }) => {
    await login(page, USERS.steward);
    const read = page.waitForResponse((response) =>
      response.url().includes(`/api/me/onboarding?org=${ORG}`),
    );
    await page.goto(`/${ORG}/${DS}/records`);
    await expect(page.getByTestId("records-list")).toBeVisible();
    expect(await (await read).json()).toEqual({ onboarding: null, workspace: "Acme (dev)" });
    await expect(offer(page)).toHaveCount(0);
  });

  test("an impersonating super admin is never offered a tour and writes nothing", async ({
    page,
  }) => {
    await login(page, USERS.superAdmin);
    await page.goto("/admin/tenants");
    await page.getByTestId(`view-as-${ORG}`).click();
    await page.getByTestId(`view-as-${ORG}-viewer`).click();
    await expect(page.getByTestId("impersonation-banner")).toBeVisible();
    expect((await stateIn(page, ORG)).onboarding).toBeNull();
    const write = await page.request.patch("/api/me/onboarding", {
      data: { org: ORG, kind: "member", dismissed: true },
    });
    expect(write.status()).toBe(403);
    await expect(offer(page)).toHaveCount(0);
    await page.getByTestId("impersonation-exit").click();
  });

  test("has no serious axe violations with the card open", async ({ browser, page }) => {
    test.setTimeout(90_000);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await join(browser, page, "axe", [triageOrg(project())]);
    await expect(offer(page)).toBeVisible();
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
});

test.describe("starting the tour again", () => {
  test("Help in the account menu starts it at step 1", async ({ page }) => {
    await login(page, USERS.steward);
    await page.goto(`/${ORG}/${DS}/records`);
    await expect(page.getByTestId("records-list")).toBeVisible();
    await page.getByTestId("user-menu").click();
    await page.getByTestId("start-tour-menu").click();
    await expect(coachmark(page)).toHaveAttribute("data-step", "workspace");
    await expect(coachmark(page)).toBeFocused();
  });

  test("⌘K's Start tour starts it at step 1", async ({ page, isMobile }) => {
    test.skip(isMobile, "the palette's keyboard shortcut is the desktop surface");
    await login(page, USERS.steward);
    await page.goto(`/${ORG}/${DS}/records`);
    await expect(page.getByTestId("records-list")).toBeVisible();
    await page.keyboard.press("ControlOrMeta+k");
    await expect(page.getByPlaceholder("Search records, pages, commands…")).toBeVisible();
    // By its id, not Enter: a record search can land above it in the list.
    await page.getByTestId("palette-start-tour").click();
    await expect(coachmark(page)).toHaveAttribute("data-step", "workspace");
    await expect(coachmark(page)).toBeFocused();
  });
});
