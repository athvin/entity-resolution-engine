import { readFileSync } from "node:fs";
import path from "node:path";
import { expect, test } from "@playwright/test";

import { DS, openPasswordForm, snap } from "./helpers";

/**
 * The M2 slice of the full-stack story: browse the real corpus, open an entity
 * with provenance, watch runs — then the operator provisions a brand-new tenant
 * through the UI and impersonates it. Requires `make frontend-dev` + seed.
 */
interface Expected {
  org: string;
  metrics: { records: number; entities: number };
}

function expected(): Expected {
  const file = path.join(__dirname, "..", "..", "dev", ".state", "expected.json");
  return JSON.parse(readFileSync(file, "utf8")) as Expected;
}

async function loginAs(page: import("@playwright/test").Page, email: string) {
  await page.goto("/login");
  await openPasswordForm(page);
  await page.getByLabel("Email").fill(email);
  await page.getByLabel("Password").fill("password-123!");
  await page.getByTestId("login-submit").click();
  await page.waitForURL(/\/dashboard$/); // the cookie is live once the redirect lands
}

test("a steward browses real golden records with provenance and history", async ({ page }) => {
  const { org } = expected();
  await loginAs(page, "steward@acme.dev");
  await expect(page).toHaveURL(new RegExp(`/${org}/${DS}/dashboard$`));

  await page.goto(`/${org}/${DS}/records`);
  // A cold route over a real lake read, the case the jobs-table wait below
  // explains: no earlier spec visits /records, so this is its first hit on a
  // fresh `next start`, and the golden-records page behind it is a real DuckLake
  // read (~1.2-1.5 s each on kind, measured 2026-12-06). It failed at the
  // default 5 s on a fresh cluster and passed in 11.7 s warm (#1761).
  await expect(page.getByTestId("snapshot-indicator")).toBeVisible({ timeout: 60_000 });
  const rows = page.getByTestId("records-list").locator("a");
  await expect(rows.first()).toBeVisible();
  await snap(page, "records-real");

  // Open the first record; the seeded corpus resolves ~800 records into ~300
  // entities, so provenance and members render from real lineage.
  await rows.first().click();
  await expect(page.getByTestId("entity-golden")).toBeVisible();
  await expect(page.getByTestId("entity-members")).toBeVisible();
  await expect(page.getByTestId("entity-timeline")).toBeVisible();
  await snap(page, "entity-real");

  await page.goto(`/${org}/${DS}/runs`);
  // Assert on the job kind every journey keeps producing, not the seed's
  // one-time train — the tenant is long-lived and each e2e pass appends jobs,
  // so train eventually scrolls out of the table's window.
  //
  // The longer budget is for a COLD route, not for slow data. `next start` has
  // to initialise this dynamic route on first hit, and the default 5s expired
  // while `jobs.isPending` was still true — with the Skeleton rendering, whose
  // markup carries no text, so the card's whole content was its own title and
  // the failure read as "element not found". The data itself is already in
  // Postgres by the time the seed finishes.
  //
  // The table shows a job's LABEL, not its kind (`JOB_KIND_LABELS`,
  // src/lib/domain/run-kinds.ts): `run_all_full` reads "Full re-resolution"
  // and `run_all_incremental` "Incremental run". This asserted the raw kind
  // `run_all` until the tier ran again on kind (#1761), after the labels had
  // replaced it.
  await expect(page.getByTestId("jobs-table")).toContainText(/Full re-resolution|Incremental run/, {
    timeout: 60_000,
  });
  await expect(page.getByTestId("runs-table")).toContainText("succeeded");
  await snap(page, "runs-real");
});

test("the operator provisions a tenant through the UI and impersonates it", async ({ page }) => {
  test.setTimeout(240_000); // real provisioning creates a database and inits a lake
  const name = `e2e${Date.now().toString(36)}`;

  await loginAs(page, "root@er.dev");
  await page.goto("/admin/tenants/new");
  await page.getByTestId("tenant-name").fill(name);
  await page.getByTestId("provision-submit").click();

  await expect(page.getByTestId("one-time-admin-key")).toContainText("erk_");
  await snap(page, "provision-onetime-key");
  await expect(page.getByTestId("provision-progress")).toContainText("active", {
    timeout: 180_000,
  });
  await snap(page, "provision-active");

  // Straight into the tenant's shoes: fresh workspace, honest empty states.
  await page.goto("/admin/tenants");
  await page.getByTestId(`view-as-${name}`).click();
  await page.getByTestId(`view-as-${name}-admin`).click();
  await expect(page.getByTestId("impersonation-banner")).toContainText(`Viewing ${name} as admin`);
  // The fresh tenant's `default` dataset may still be provisioning (its lake
  // and starter config are a job); the dataset guard shows "Setting up…" and
  // polls until it flips active, so give the dashboard the job's time rather
  // than the default expect budget.
  await expect(page.getByTestId("dashboard")).toBeVisible({ timeout: 60_000 });
  await snap(page, "impersonated-fresh-tenant");

  await page.getByTestId("impersonation-exit").click();
  await expect(page).toHaveURL(/\/admin\/tenants$/);
});
