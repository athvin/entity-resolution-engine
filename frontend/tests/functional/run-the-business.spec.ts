import { expect, test } from "@playwright/test";

import { firstRunOrg, login, ORG, USERS } from "./helpers";
import { recordAnimations, seenAnimations } from "./motion";

test.describe("tenant lifecycle", () => {
  test("the operator suspends and resumes a tenant; the freeze is real", async ({
    page,
    isMobile,
  }) => {
    test.skip(isMobile, "state-mutating flow runs once, on desktop");
    await login(page, USERS.superAdmin);
    // mutable-dev is the desktop mutation org; its state round-trips here.
    await page.goto("/admin/tenants/mutable-dev");
    await page.getByTestId("suspend-org").click();
    await expect(page.getByTestId("tenant-detail")).toContainText("suspended");
    await expect(page.getByTestId("resume-org")).toBeVisible();

    // A suspended org refuses work through the same guards production uses.
    const refused = await page.request.post("/api/orgs/mutable-dev/datasets/default/jobs/submit", {
      data: { kind: "train", intent: "lifecycle-check-1" },
    });
    expect(refused.status()).toBe(409);

    await page.getByTestId("resume-org").click();
    await expect(page.getByTestId("suspend-org")).toBeVisible();
    // Purge stays honest: visible, disabled, explained.
    await expect(page.getByTestId("lifecycle-card").getByText("Purge")).toBeDisabled();
  });
});

test.describe("audit feeds", () => {
  test("the tenant trail shows person-attributed mutations to admins only", async ({ page }) => {
    await login(page, USERS.admin);
    await page.goto(`/${ORG}/settings/audit`);
    const rows = page.getByTestId("audit-rows");
    await expect(rows).toContainText("steward.resolve_review");
    await expect(rows).toContainText("user:steward@acme.dev");
    await expect(rows).toContainText("schedule.create");
    // The export is the same page as CSV, served through the BFF with a
    // download disposition (spec 5.23's export half).
    const exportLink = page.getByTestId("audit-export");
    await expect(exportLink).toHaveAttribute("href", `/api/orgs/${ORG}/audit?format=csv&limit=100`);
    const download = await page.request.get(`/api/orgs/${ORG}/audit?format=csv&limit=100`);
    expect(download.status()).toBe(200);
    expect(download.headers()["content-type"]).toContain("text/csv");
    expect(await download.text()).toContain("steward.resolve_review");
  });

  test("stewards get the honest admin-only state, not an error page", async ({ page }) => {
    await login(page, USERS.steward);
    await page.goto(`/${ORG}/settings/audit`);
    await expect(page.getByTestId("audit-forbidden")).toContainText("admin-only");
  });

  test("the operator's global feed merges both trails", async ({ page }) => {
    await login(page, USERS.superAdmin);
    await page.goto("/admin/audit");
    await expect(page.getByTestId("audit-control-plane")).toContainText("steward.resolve_review");
    // The app tier carries at least this session's login row.
    await expect(page.getByTestId("audit-app")).toContainText("auth.login");
  });
});

test.describe("fresh-tenant onboarding", () => {
  test("the empty dashboard is a checklist, and precondition failures are explained", async ({
    page,
    isMobile,
  }) => {
    test.skip(isMobile, "state-mutating flow runs once, on desktop");
    await login(page, USERS.steward);
    await page.goto("/fresh-dev/default/dashboard");
    const checklist = page.getByTestId("onboarding-checklist");
    await expect(checklist).toContainText("Three steps to your first golden records");
    await expect(page.getByTestId("precondition-note")).toContainText(
      "2 imports delivered and waiting on the model — they were not lost",
    );

    // Deliveries exist, so training is armed; the run stays gated until it lands.
    await expect(page.getByTestId("onboarding-run")).toBeDisabled();
    await page.getByTestId("onboarding-train").click();
    await expect(page.getByTestId("onboarding-run")).toBeEnabled({ timeout: 10_000 });
  });
});

// #1350. The checklist's last step, run and watched to its end. The dashboard
// reads the numbers the moment the run succeeds, rather than on its 30 s poll,
// and the first results take the checklist's place with the app's one
// flourish. A later visit finds the same card, still.
test.describe("the first results land", () => {
  test("a watched first run ends in its results card, and a later visit finds it still", async ({
    page,
  }, testInfo) => {
    test.setTimeout(90_000);
    // A first run happens once, so each retry takes a tenant that has not had one.
    const org = firstRunOrg(testInfo.project.name, testInfo.retry);
    await login(page, USERS.steward);
    await page.goto(`/${org}/default/dashboard`);
    const checklist = page.getByTestId("onboarding-checklist");
    const run = page.getByTestId("onboarding-run");
    await expect(checklist).toBeVisible();
    await expect(run).toBeEnabled();

    await recordAnimations(page);
    await run.click();
    // The step says it is running while it is, so it cannot be started twice.
    await expect(run).toHaveText("Resolving…");
    await expect(run).toBeDisabled();

    // Followed on the dashboard's strip to its end, then the results, in the
    // checklist's place.
    const card = page.getByTestId("first-results");
    await expect(card).toBeVisible({ timeout: 45_000 });
    await expect(checklist).toHaveCount(0);
    await expect(card).toHaveAttribute("data-watched", "true");
    // 1,200 records in 210 groups fold 260 away: 940 golden records out.
    await expect(page.getByTestId("first-results-records")).toContainText("1,200");
    await expect(page.getByTestId("first-results-groups")).toContainText("210");
    await expect(page.getByTestId("first-results-folded")).toContainText("260");
    await expect(page.getByTestId("first-results-golden")).toContainText("940");
    await expect(page.getByTestId("first-results-close")).toContainText("18");
    await expect(page.getByTestId("first-results-review")).toHaveText("Review the 18 close calls");
    await expect(page.getByTestId("tile-records")).toContainText("1,200");
    await expect.poll(() => seenAnimations(page)).toContain("bar-grow");

    // Arriving later: the same card, with nothing on it moving.
    await page.reload();
    await expect(card).toBeVisible();
    await expect(card).toHaveAttribute("data-watched", "false");
    await expect(page.getByTestId("first-results-golden")).toContainText("940");
    await expect(card.locator("[class*='animate-']")).toHaveCount(0);
  });

  test("first results visual baseline @visual", async ({ page }) => {
    // `firstdone-dev` is the same tenant after its first run: what a later
    // visit sees, taken at rest.
    await login(page, USERS.steward);
    await page.goto("/firstdone-dev/default/dashboard");
    const card = page.getByTestId("first-results");
    await expect(card).toHaveAttribute("data-watched", "false");
    await expect(page.getByTestId("first-results-golden")).toContainText("940");
    await expect(card).toHaveScreenshot("first-results.png");
  });
});
