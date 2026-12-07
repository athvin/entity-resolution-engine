import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";

import { chooseGoogleAccount } from "./helpers";

/**
 * The founder tour, "build it" (#1406), walked by a brand-new founder through
 * the real product: the offer, a dataset, the Meridian sample through the real
 * source wizard, its run, a decision, a golden record, and a first API call
 * with a key of their own.
 *
 * The founder's workspace is named `Tour …`, so its slug starts `tour-`: the
 * mock runs such a founder's sample upload as a real run to watch and lands
 * results when it finishes (`isTourOrg` in tests/mock-erserver/server.mjs). A
 * `Tourfail …` workspace's run fails instead.
 *
 * Every arrival is new and unique to the device project and the attempt, since
 * the projects share one mock and one database and a retry must not find the
 * first attempt's founder already there.
 */

const PROJECT_TAG: Record<string, string> = {
  "desktop-chromium": "dc",
  "mobile-safari": "ms",
  "mobile-chrome": "mc",
};

/** Short, so the slug keeps it: slugs are cut at 48 characters. */
function attempt(): string {
  const { project, retry, repeatEachIndex } = test.info();
  return `${PROJECT_TAG[project.name] ?? "x"}${String(retry)}${String(repeatEachIndex)}`;
}

interface Read {
  onboarding: {
    kind: string;
    startedAt: string | null;
    completedAt: string | null;
    dismissedAt: string | null;
    lastStep: string | null;
  } | null;
}

async function stateIn(page: Page, org: string): Promise<Read> {
  const response = await page.request.get(`/api/me/onboarding?org=${org}`);
  expect(response.ok()).toBe(true);
  return (await response.json()) as Read;
}

/** A new founder, through Google and the founder path's own route. */
async function found(page: Page, prefix: "Tour" | "Tourfail", label: string): Promise<string> {
  const email = `${label}.${attempt()}@founder-tour.test`;
  await chooseGoogleAccount(page.context(), { sub: `sub-${email}`, email, name: label });
  await page.goto("/api/auth/sso/google/start");
  await expect(page).toHaveURL(/\/welcome$/);
  const response = await page.request.post("/api/auth/signup/workspace", {
    data: {
      display_name: `${prefix} ${label} ${attempt()}`,
      entity_type: "person",
      terms_accepted: true,
    },
  });
  expect(response.status()).toBe(201);
  return ((await response.json()) as { org: string }).org;
}

const coachmark = (page: Page) => page.getByTestId("tour-coachmark");
const next = (page: Page) => page.getByTestId("tour-next");

async function axeClean(page: Page, where: string): Promise<void> {
  const results = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa"]).analyze();
  const serious = results.violations.filter((violation) =>
    ["serious", "critical"].includes(violation.impact ?? ""),
  );
  expect(serious.map((violation) => `${where} — ${violation.id}: ${violation.help}`)).toEqual([]);
}

/** From the offer to the sample's run (steps 1–3), returning on step 4. */
async function walkToRun(page: Page, org: string, check?: (step: string) => Promise<void>) {
  await page.goto(`/${org}`);
  await page.getByTestId("tour-offer-start").click();

  // 1. The workspace, stepped past from the keyboard.
  await expect(coachmark(page)).toHaveAttribute("data-step", "workspace");
  await expect(coachmark(page)).toBeFocused();
  await check?.("workspace");
  await page.keyboard.press("ArrowRight");

  // 2. A dataset, suggested as the sample's, of the kind chosen at signup.
  await expect(coachmark(page)).toHaveAttribute("data-step", "create-dataset");
  await expect(page).toHaveURL(new RegExp(`/${org}/datasets/new\\?sample=1$`));
  await expect(page.getByTestId("dataset-name")).toHaveValue("meridian-sample");
  await expect(page.getByTestId("entity-type-person")).toBeChecked();
  await expect(next(page)).toBeDisabled();
  await check?.("create-dataset");
  await page.getByTestId("create-dataset").click();
  // Its own link moves the tour on, into the new dataset's source wizard.
  await page.getByTestId("add-first-source").click();
  // Created as the tour's sample (#1787), through the BFF's operator path,
  // so its records stay out of the free plan's 200.
  const listed = (await (await page.request.get(`/api/orgs/${org}/datasets`)).json()) as {
    name: string;
    sample?: boolean;
  }[];
  expect(listed.find((dataset) => dataset.name === "meridian-sample")?.sample).toBe(true);

  // 3. The sample, through the real wizard.
  await expect(coachmark(page)).toHaveAttribute("data-step", "add-source");
  await expect(page).toHaveURL(new RegExp(`/${org}/meridian-sample/sources/new$`));
  await check?.("add-source");
  await page.getByTestId("wizard-use-sample").click();
  await expect(page.getByTestId("wizard-profile")).toContainText("198 sample rows, 11 columns");
  await page.getByTestId("wizard-next").click();
  await expect(page.getByTestId("map-given_name")).toHaveValue("first_name");
  await expect(page.getByTestId("map-email")).toHaveValue("email");
  await page.getByTestId("wizard-next").click();
  await expect(page.getByTestId("wizard-id-column")).toHaveValue("contact_id");
  await expect(page.getByTestId("wizard-updated-column")).toHaveValue("updated_at");
  await page.getByTestId("wizard-next").click();
  await page.getByTestId("wizard-activate-run").click();
  await page.waitForURL(/\/runs\//);

  // 4. The sample's own run, watched where the wizard landed.
  await expect(coachmark(page)).toHaveAttribute("data-step", "run");
}

test.describe("the founder tour", () => {
  test("a new founder builds the whole loop, from the offer to a first API call", async ({
    page,
    context,
    isMobile,
  }) => {
    test.skip(
      isMobile,
      "the whole loop runs once, on desktop; a phone walks its first steps below",
    );
    test.setTimeout(180_000);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await context.grantPermissions(["clipboard-read", "clipboard-write"]);
    const org = await found(page, "Tour", "loop");
    await walkToRun(page, org, (step) => axeClean(page, step));
    // The flag is the tour's sample's alone: any other name is refused, and
    // an ordinary dataset is never one.
    const refused = await page.request.post(`/api/orgs/${org}/datasets`, {
      data: { name: "not-the-sample", sample: true },
    });
    expect(refused.status()).toBe(422);

    // Next waits on the run itself, which the run page is following.
    await expect(next(page)).toHaveText("Done — next", { timeout: 30_000 });
    await expect(page.getByTestId("tour-skip-ahead")).toHaveCount(0);
    await axeClean(page, "run");
    await next(page).click();

    // 5. A close call, decided for real.
    await expect(coachmark(page)).toHaveAttribute("data-step", "review");
    await expect(page).toHaveURL(new RegExp(`/${org}/meridian-sample/reviews$`));
    await expect(next(page)).toBeDisabled();
    await axeClean(page, "review");
    await page.getByTestId("resolve-match").click();
    await expect(next(page)).toHaveText("Done — next", { timeout: 15_000 });
    await next(page).click();

    // 6. A golden record and its lineage.
    await expect(coachmark(page)).toHaveAttribute("data-step", "golden-record");
    await expect(page).toHaveURL(new RegExp(`/${org}/meridian-sample/records$`));
    await page.getByTestId("records-list").getByRole("link").first().click();
    await expect(page).toHaveURL(new RegExp(`/${org}/meridian-sample/records/[^/]+$`));
    await expect(next(page)).toHaveText("Done — next");
    // The spotlight has moved to the record's lineage.
    await expect(page.getByTestId("entity-members")).toBeVisible();
    await axeClean(page, "golden-record");
    await next(page).click();

    // 7. A key of their own, and the first call against this dataset.
    await expect(coachmark(page)).toHaveAttribute("data-step", "api");
    await expect(page).toHaveURL(new RegExp(`/${org}/settings/api-keys\\?ds=meridian-sample$`));
    const command = page.getByTestId("api-first-call-command");
    await expect(command).toContainText(
      `"http://localhost:3100/v1/orgs/${org}/datasets/meridian-sample"`,
    );
    await expect(command).toContainText("$ER_API_KEY");
    await axeClean(page, "api");
    await page.getByTestId("api-key-create").click();
    await expect(page.getByTestId("api-key-plaintext")).toBeVisible();
    await page.getByTestId("api-first-call-copy").click();
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    expect(copied).toContain(`/v1/orgs/${org}/datasets/meridian-sample`);
    expect(copied).toContain("$ER_API_KEY");
    // The key itself is never in the command.
    const key = (await page.getByTestId("api-key-plaintext").textContent()) ?? "";
    expect(key.length).toBeGreaterThan(8);
    expect(copied).not.toContain(key);
    await expect(next(page)).toHaveText("Done — next");
    await next(page).click();

    // The closing card, then done for good.
    await expect(coachmark(page)).toHaveAttribute("data-step", "done");
    await expect(page.getByTestId("tour-position")).toHaveCount(0);
    await axeClean(page, "done");
    await next(page).click();
    await expect(coachmark(page)).toHaveCount(0);
    await expect.poll(async () => (await stateIn(page, org)).onboarding?.completedAt).toBeTruthy();
  });

  test("leaving at the run and coming back resumes at the run", async ({ page, isMobile }) => {
    test.skip(isMobile, "the wizard walk runs once, on desktop");
    test.setTimeout(150_000);
    const org = await found(page, "Tour", "resume");
    await walkToRun(page, org);
    await page.getByTestId("tour-exit").click();
    await expect(coachmark(page)).toHaveCount(0);
    await expect.poll(async () => (await stateIn(page, org)).onboarding?.lastStep).toBe("run");

    // Back another day, from the workspace's home.
    await page.goto(`/${org}`);
    await expect(page.getByTestId("tour-offer").getByRole("heading")).toContainText("Pick up");
    await page.getByTestId("tour-offer-start").click();
    await expect(coachmark(page)).toHaveAttribute("data-step", "run");
    await expect(page).toHaveURL(new RegExp(`/${org}/meridian-sample/runs`));
    await expect(page.getByTestId("tour-spotlight")).toBeVisible();
  });

  test("a failed run shows its real error, and Skip ahead reaches the API", async ({
    page,
    isMobile,
  }) => {
    test.skip(isMobile, "the wizard walk runs once, on desktop");
    test.setTimeout(150_000);
    const org = await found(page, "Tourfail", "fail");
    await walkToRun(page, org);
    // The run page says what happened, in the engine's own words.
    await expect(page.getByTestId("job-detail")).toContainText("0 parseable values", {
      timeout: 30_000,
    });
    await expect(next(page)).toBeDisabled();
    await page.getByTestId("tour-skip-ahead").click();
    await expect(coachmark(page)).toHaveAttribute("data-step", "api");
    await expect(page).toHaveURL(new RegExp(`/${org}/settings/api-keys`));
  });

  test("Continue the tour stands where the checklist would, until the tour is done with", async ({
    page,
  }) => {
    test.setTimeout(90_000);
    const org = await found(page, "Tour", "continue");
    await page.goto(`/${org}/default/dashboard`);
    await expect(page.getByTestId("continue-tour")).toBeVisible();
    await expect(page.getByTestId("onboarding-checklist")).toHaveCount(0);
    // Skipping the tour hands the empty dataset back to its checklist.
    await page.getByTestId("tour-offer-skip").press("Enter");
    await expect(page.getByTestId("onboarding-checklist")).toBeVisible();
    await expect(page.getByTestId("continue-tour")).toHaveCount(0);
  });

  test("on a phone the steps are a sheet with 44px controls that never hides the page", async ({
    page,
    isMobile,
  }) => {
    test.skip(!isMobile, "the phone's layout");
    test.setTimeout(120_000);
    const org = await found(page, "Tour", "phone");
    await page.goto(`/${org}`);
    await page.getByTestId("tour-offer-start").click();
    await expect(coachmark(page)).toHaveAttribute("data-step", "workspace");
    await expect(coachmark(page)).toHaveAttribute("data-layout", /^sheet-/);
    for (const id of ["tour-exit", "tour-next"]) {
      const box = await page.getByTestId(id).boundingBox();
      expect(box?.height ?? 0).toBeGreaterThanOrEqual(44);
    }
    await next(page).click();
    await expect(coachmark(page)).toHaveAttribute("data-step", "create-dataset");
    await page.getByTestId("create-dataset").scrollIntoViewIfNeeded();
    // A real tap: nothing of the sheet's sits over the form's own button.
    await page.getByTestId("create-dataset").click();
    await page.getByTestId("add-first-source").click();
    await expect(coachmark(page)).toHaveAttribute("data-step", "add-source");
    await page.getByTestId("wizard-use-sample").click();
    await expect(page.getByTestId("wizard-profile")).toContainText("198 sample rows");
    await page.getByTestId("wizard-next").scrollIntoViewIfNeeded();
    await page.getByTestId("wizard-next").click();
    await expect(page.getByTestId("map-given_name")).toHaveValue("first_name");
  });
});
