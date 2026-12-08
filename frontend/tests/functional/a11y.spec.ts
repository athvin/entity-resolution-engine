import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";

import { chooseGoogleAccount, DS, login, ORG, USERS, type ChosenAccount } from "./helpers";

/**
 * The M5 accessibility gate: zero serious/critical axe violations on every
 * core screen, checked on real fixture data. Radix primitives carry most of
 * the weight; this catches what slips around them.
 */

/**
 * Walk /welcome to `beat` (#1403). Creation and status are stubbed: the sweep
 * looks at each beat's markup and must not found a workspace to do it.
 */
async function welcomeBeat(
  page: Page,
  beat: "name" | "kind" | "provisioning" | "ready",
): Promise<void> {
  await page.route("**/api/auth/signup/workspace", (route) =>
    route.fulfill({ status: 201, json: { org: "a11y-ops", state: "provisioning" } }),
  );
  await page.route("**/api/auth/signup/status**", (route) =>
    route.fulfill({
      json: { org: "a11y-ops", phase: beat === "ready" ? "active" : "config_ready", failed: false },
    }),
  );
  await page.getByTestId("welcome-continue").click();
  if (beat === "name") {
    await page.getByTestId("welcome-name").fill("A11y Ops");
    return;
  }
  await page.getByTestId("welcome-name").fill("A11y Ops");
  await page.getByTestId("welcome-name-next").click();
  await page.getByTestId("welcome-terms").check();
  if (beat === "kind") return;
  await page.getByTestId("welcome-submit").click();
  if (beat === "provisioning") {
    await expect(page.getByTestId("welcome-piece-config_ready")).toHaveAttribute(
      "data-landed",
      "true",
    );
    return;
  }
  await expect(page.getByTestId("welcome-ready")).toBeVisible();
}

const SCREENS: {
  name: string;
  path: string;
  ready: (page: Page) => Promise<void>;
  /**
   * Skip the fixture login for a screen that is reachable without a session.
   * `exactOptionalPropertyTypes` is on, so this is explicitly `| undefined`
   * rather than a bare optional.
   */
  anonymous?: boolean | undefined;
  /**
   * Who the sweep logs in as; the steward when unset. The admin surface and
   * the tenant audit trail render their real content only for their own
   * roles — sweeping them as the steward would audit a forbidden-state
   * message and report the actual screen clean without ever seeing it.
   */
  user?: string | undefined;
  /**
   * Arrive through Google sign-in as this mock-IdP account first (#1400): the
   * screens the first-sign-in router sends people to exist only with the
   * pending identity the callback writes. Implies no fixture login.
   */
  google?: ChosenAccount | undefined;
}[] = [
  {
    // The public landing page. Listed first because it is the only screen a
    // visitor sees before deciding whether to use the product at all.
    name: "landing",
    path: "/",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByTestId("marketing-hero")).toBeVisible();
    },
  },
  {
    name: "developer-docs",
    path: "/docs",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByTestId("developer-docs")).toBeVisible();
    },
  },
  {
    // Listed in the change that adds it (#867): the public API reference,
    // anonymous like the guide it sits under.
    name: "api-docs",
    path: "/docs/api",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByTestId("api-docs")).toBeVisible();
    },
  },
  {
    name: "pricing",
    path: "/pricing",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByTestId("pricing-tier")).toHaveText("Professional");
    },
  },
  {
    name: "product",
    path: "/product",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "feature-data-prep",
    path: "/features/data-prep",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByTestId("prep-desk")).toBeVisible();
    },
  },
  {
    name: "feature-matching",
    path: "/features/matching",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "feature-review",
    path: "/features/review",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "feature-golden-records",
    path: "/features/golden-records",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "solutions",
    path: "/solutions",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "solution-role",
    path: "/solutions/roles/salesforce-admins",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "solution-industry",
    path: "/solutions/industries/healthcare-and-life-sciences",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "integrations",
    path: "/integrations",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "security",
    path: "/security",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "faq",
    path: "/faq",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "resources",
    path: "/resources",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "resource-article",
    path: "/resources/matching-rules-explained",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "blog",
    path: "/blog",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "blog-post",
    path: "/blog/estimating-what-duplicates-cost",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "about",
    path: "/about",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "contact",
    path: "/contact",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "legal-privacy",
    path: "/legal/privacy",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    },
  },
  {
    name: "legal-terms",
    path: "/legal/terms",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { name: "Terms of service" })).toBeVisible();
    },
  },
  {
    name: "legal-cookies",
    path: "/legal/cookies",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("button", { name: "Save my choices" })).toBeVisible();
    },
  },
  {
    name: "legal-refunds",
    path: "/legal/refunds",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByRole("heading", { name: "Refund policy" })).toBeVisible();
    },
  },
  {
    name: "dashboard",
    path: `/${ORG}/${DS}/dashboard`,
    ready: async (page) => {
      await expect(page.getByTestId("tile-records")).toContainText("800");
    },
  },
  {
    // The dashboard of a tenant whose first run just landed (#1350): the
    // first-results card, its figures and its decorative bars.
    name: "dashboard, first results",
    path: `/firstdone-dev/${DS}/dashboard`,
    ready: async (page) => {
      await expect(page.getByTestId("first-results-golden")).toContainText("940");
    },
  },
  {
    name: "records",
    path: `/${ORG}/${DS}/records`,
    ready: async (page) => {
      await expect(page.getByTestId("records-list")).toBeVisible();
    },
  },
  // The page the unmerge and merge receipts animate on (#1343): swept before
  // anything moves there, so a later failure points at the motion and not at
  // markup that was never checked.
  {
    name: "entity-detail",
    path: `/${ORG}/${DS}/records/01jm0e000000`,
    ready: async (page) => {
      await expect(page.getByTestId("entity-timeline")).toContainText("joined");
    },
  },
  {
    name: "reviews",
    path: `/${ORG}/${DS}/reviews`,
    ready: async (page) => {
      await expect(page.getByTestId("review-inbox")).toBeVisible();
    },
  },
  {
    // #1613: the tab where a person reads, and undoes, what the AI decided.
    name: "reviews-decided-by-ai",
    path: `/${ORG}/${DS}/reviews`,
    ready: async (page) => {
      await page.getByTestId("tab-ai").click();
      await expect(page.getByTestId("ai-decision-01jmaidec00002")).toBeVisible();
    },
  },
  {
    name: "writeback",
    path: `/${ORG}/${DS}/writeback`,
    ready: async (page) => {
      await expect(page.getByTestId("writeback-table")).toBeVisible();
    },
  },
  {
    name: "duplicates",
    path: `/${ORG}/${DS}/duplicates`,
    ready: async (page) => {
      await expect(page.getByTestId("duplicate-groups")).toBeVisible();
    },
  },
  {
    // The manage screen and the create wizard are org-level: they are ABOUT
    // datasets rather than inside one. `datasets-dev` is the only fixture
    // with more than one, so it is the only place the table has rows worth
    // auditing.
    name: "datasets",
    path: `/datasets-dev/datasets`,
    ready: async (page) => {
      await expect(page.getByTestId("datasets")).toContainText("Accounts");
    },
  },
  {
    name: "new-dataset",
    path: `/datasets-dev/datasets/new`,
    ready: async (page) => {
      await expect(page.getByTestId("new-dataset-form")).toBeVisible();
    },
  },
  {
    name: "members",
    path: `/${ORG}/settings/members`,
    ready: async (page) => {
      await expect(page.getByTestId("members-table")).toBeVisible();
    },
  },
  {
    name: "runs",
    path: `/${ORG}/${DS}/runs`,
    ready: async (page) => {
      await expect(page.getByTestId("runs-table")).toBeVisible();
    },
  },
  // Run detail in both of its working states, for the same reason as entity
  // detail: the pipeline rail (#1345) moves here.
  {
    name: "run-detail-running",
    path: `/${ORG}/${DS}/runs/01jm000000000000000000000c`,
    ready: async (page) => {
      await expect(page.getByTestId("job-detail")).toBeVisible();
      await expect(page.getByTestId("job-tasks")).toBeVisible();
    },
  },
  {
    name: "run-detail-failed",
    path: `/${ORG}/${DS}/runs/01jm000000000000000000000b`,
    ready: async (page) => {
      await expect(page.getByTestId("job-error")).toContainText("transient_io");
    },
  },
  {
    name: "sources",
    path: `/${ORG}/${DS}/sources`,
    ready: async (page) => {
      await expect(page.getByTestId("receipts")).toBeVisible();
    },
  },
  {
    name: "config-studio",
    path: `/${ORG}/${DS}/settings/config`,
    ready: async (page) => {
      await expect(page.getByTestId("threshold-editor")).toBeVisible();
      await expect(page.getByTestId("ignore-words-ready")).toBeVisible();
    },
  },
  {
    name: "campaigns",
    path: `/${ORG}/${DS}/campaigns`,
    ready: async (page) => {
      await expect(page.getByTestId("campaigns-page")).toBeVisible();
    },
  },
  {
    name: "assistant",
    path: `/${ORG}/${DS}/assistant`,
    ready: async (page) => {
      await expect(page.getByTestId("assistant-suggestions")).toBeVisible();
    },
  },
  {
    // Added in the same change as the screen, for the reason the comment below
    // gives. This one has a keyboard-first flow, so the axe sweep is doing more
    // than usual here: the buttons carry visible `kbd` hints and must still be
    // reachable and named without them.
    name: "labeling",
    path: `/${ORG}/${DS}/labeling`,
    ready: async (page) => {
      await expect(page.getByTestId("labeling-queue")).toBeVisible();
    },
  },
  {
    // A screen absent from this array is silently unchecked, which is why the
    // models page is listed in the same change that adds it.
    name: "models",
    path: `/${ORG}/${DS}/settings/models`,
    ready: async (page) => {
      await expect(page.getByTestId("models-table")).toBeVisible();
    },
  },
  {
    // Four tiles with sparklines and a wide table: the chart is hand-rolled DOM
    // precisely so it is legible to assistive tech, which is only true if
    // something checks.
    name: "insights",
    path: `/${ORG}/${DS}/insights`,
    ready: async (page) => {
      await expect(page.getByTestId("insights-series")).toBeVisible();
    },
  },
  {
    // Listed in the change that adds it, per the models rule above: a screen
    // absent from this array is silently unchecked, which is indistinguishable
    // from a screen that passes. This one carries a tablist and an expandable
    // table — both ARIA state axe can actually arbitrate.
    name: "profile",
    path: `/${ORG}/${DS}/profile`,
    ready: async (page) => {
      await expect(page.getByTestId("column-table")).toBeVisible();
    },
  },
  {
    // Listed in the change that adds it (#1608). As an admin, so the sweep
    // reads the add form's provider choice, directions and settings fields
    // as well as the list with its badges and health.
    name: "connections",
    path: `/${ORG}/settings/connections`,
    user: USERS.admin,
    ready: async (page) => {
      await expect(page.getByTestId("connection-new")).toBeVisible();
      await expect(page.getByTestId("connection-health").first()).toBeVisible();
    },
  },
  {
    // Listed in the change that adds it (#1608): the steward's read-only
    // pipeline — every lane, the run and the destinations.
    name: "pipeline",
    path: `/${ORG}/${DS}/pipeline`,
    ready: async (page) => {
      await expect(page.getByTestId("pipeline-source-crm")).toContainText("Last landed");
      await expect(page.getByTestId("pipeline-destinations")).toContainText("Signed webhook");
      // The destination's last delivery, refused, with the steward's Retry (#1727).
      await expect(page.getByTestId("pipeline-destination-reason")).toContainText("Access refused");
      await expect(page.getByTestId("pipeline-destination-deliver")).toHaveText("Retry");
    },
  },
  {
    // A destination's delivery journal, opened (#1727): per-run entries, each
    // kind's state chip, the sent files' locations and the refusal's detail.
    name: "pipeline-journal",
    path: `/${ORG}/${DS}/pipeline`,
    ready: async (page) => {
      const destination = page.getByTestId("pipeline-destination-01jmbind000000000000000002");
      await destination.getByTestId("pipeline-destination-journal-toggle").click();
      await expect(destination.getByTestId("pipeline-journal-run")).toHaveCount(2);
      await expect(destination.getByTestId("pipeline-destination-journal")).toContainText(
        "1,204 rows",
      );
    },
  },
  {
    // The admin's inline pull form, opened on the unbound source: the
    // connection picker with its disabled S3 option, the object and mode
    // fields and the schedule builder (#1608).
    name: "pipeline-add-pull",
    path: `/${ORG}/${DS}/pipeline`,
    user: USERS.admin,
    ready: async (page) => {
      const billing = page.getByTestId("pipeline-source-billing");
      await billing.getByTestId("pipeline-source-add").click();
      await expect(billing.getByTestId("cron-builder")).toBeVisible();
    },
  },
  {
    // Same rule as the models page above: listed in the change that adds it.
    // This one has the most form controls of any settings screen — a checkbox
    // per catalogued event and two filter selects — so it is the one most
    // likely to grow an unlabelled control.
    name: "webhooks",
    path: `/${ORG}/settings/webhooks`,
    ready: async (page) => {
      await expect(page.getByTestId("webhooks-deliveries")).toBeVisible();
    },
  },
  {
    // Listed in the change that adds it (#866). The sweep's steward sees the
    // admin-only notice: the page's whole non-admin rendering.
    name: "api-keys",
    path: `/${ORG}/settings/api-keys`,
    ready: async (page) => {
      await expect(page.getByTestId("api-keys-admin-only")).toBeVisible();
    },
  },
  {
    // Same rule again: listed in the change that adds it. The sweep logs in as
    // a STEWARD, and this screen is admin-write — so it is also the check that
    // the read-only rendering is complete rather than a page of disabled
    // controls with no accessible explanation of why.
    name: "ai-settings",
    path: `/${ORG}/settings/ai`,
    ready: async (page) => {
      await expect(page.getByTestId("ai-settings")).toBeVisible();
    },
  },
  {
    // Listed in the change that adds it (#1522): connected records against the
    // record allowance, readable by any member.
    name: "usage-settings",
    path: `/${ORG}/settings/usage`,
    ready: async (page) => {
      await expect(page.getByTestId("record-usage-total")).toBeVisible();
    },
  },
  {
    // The two screens an unauthenticated user ever sees, and the highest-value
    // accessibility targets in the app: label/input association, error
    // announcement and focus order on a credential form (#767).
    name: "login",
    path: "/login",
    anonymous: true,
    ready: async (page) => {
      // The functional tier runs with Google sign-in on, so this is the front
      // door (#1403): the scene, Google first, and the password form opened
      // so its labels and error announcement are swept too.
      await expect(page.getByTestId("login-scene")).toBeVisible();
      await page.getByTestId("login-password-toggle").click();
      await expect(page.getByLabel("Email")).toBeVisible();
    },
  },
  {
    name: "reset",
    path: "/reset",
    anonymous: true,
    ready: async (page) => {
      await expect(page.getByTestId("reset-request-card")).toBeVisible();
    },
  },
  {
    // The first-sign-in router's member destination (#1400), with a live
    // fixture invite waiting for this address (test-fixtures.ts).
    name: "join",
    path: "/join",
    anonymous: true,
    google: { sub: "a11y-join", email: "a11y-join@acme.dev", name: "Jo Inn" },
    ready: async (page) => {
      await expect(page.getByTestId("join-submit")).toBeVisible();
    },
  },
  {
    // The same page when the only invite has expired (the fixture's lapsed@).
    name: "join-expired",
    path: "/join",
    anonymous: true,
    google: { sub: "a11y-lapsed", email: "lapsed@acme.dev" },
    ready: async (page) => {
      await expect(page.getByTestId("join-summary")).toContainText("expired");
    },
  },
  {
    // The founder destination (#1400), beat by beat (#1403). The provisioning
    // and ready beats answer from stubs, so the sweep founds no workspace.
    name: "welcome-identity",
    path: "/welcome",
    anonymous: true,
    google: { sub: "a11y-founder", email: "a11y-founder@new.test" },
    ready: async (page) => {
      await expect(page.getByTestId("welcome-card")).toHaveAttribute("data-beat", "identity");
    },
  },
  {
    name: "welcome-name",
    path: "/welcome",
    anonymous: true,
    google: { sub: "a11y-founder", email: "a11y-founder@new.test" },
    ready: async (page) => {
      await welcomeBeat(page, "name");
    },
  },
  {
    name: "welcome-kind",
    path: "/welcome",
    anonymous: true,
    google: { sub: "a11y-founder", email: "a11y-founder@new.test" },
    ready: async (page) => {
      await welcomeBeat(page, "kind");
    },
  },
  {
    name: "welcome-provisioning",
    path: "/welcome",
    anonymous: true,
    google: { sub: "a11y-founder", email: "a11y-founder@new.test" },
    ready: async (page) => {
      await welcomeBeat(page, "provisioning");
    },
  },
  {
    name: "welcome-ready",
    path: "/welcome",
    anonymous: true,
    google: { sub: "a11y-founder", email: "a11y-founder@new.test" },
    ready: async (page) => {
      await welcomeBeat(page, "ready");
    },
  },
  {
    // The admin surface (#767). `/admin` itself is redirect-only (it
    // `redirect()`s to tenants) and so is `/{org}` (a client-side dispatcher
    // that `router.replace`s to a dataset) — both legitimately unswept per
    // screens.md's own rule. These five render real screens, two of them the
    // dense tables dense-surfaces.md is about.
    name: "admin-audit",
    path: "/admin/audit",
    user: USERS.superAdmin,
    ready: async (page) => {
      await expect(page.getByTestId("audit-control-plane")).toBeVisible();
    },
  },
  {
    // The staff Sign-ups view (#1846): the filter form, the table of fixture
    // users and the pager — the dense surface staff export from.
    name: "admin-signups",
    path: "/admin/signups",
    user: USERS.superAdmin,
    ready: async (page) => {
      await expect(page.getByTestId("signups-table")).toBeVisible();
      await expect(page.getByTestId("signups-summary")).toBeVisible();
    },
  },
  {
    name: "admin-queue",
    path: "/admin/queue",
    user: USERS.superAdmin,
    ready: async (page) => {
      await expect(page.getByTestId("global-queue")).toBeVisible();
    },
  },
  {
    name: "admin-tenants",
    path: "/admin/tenants",
    user: USERS.superAdmin,
    ready: async (page) => {
      await expect(page.getByTestId("tenants-list")).toBeVisible();
    },
  },
  {
    name: "admin-tenant-detail",
    path: `/admin/tenants/${ORG}`,
    user: USERS.superAdmin,
    ready: async (page) => {
      await expect(page.getByTestId("tenant-detail")).toBeVisible();
    },
  },
  {
    name: "admin-new-tenant",
    path: "/admin/tenants/new",
    user: USERS.superAdmin,
    ready: async (page) => {
      await expect(page.getByTestId("new-tenant-form")).toBeVisible();
    },
  },
  {
    // Admin-gated: the steward sees only the forbidden-state message, which is
    // not the screen (#767). The export anchor and the table both land here.
    name: "tenant-audit",
    path: `/${ORG}/settings/audit`,
    user: USERS.admin,
    ready: async (page) => {
      await expect(page.getByTestId("audit-rows")).toBeVisible();
    },
  },
  {
    name: "settings-profile",
    path: `/${ORG}/settings/profile`,
    ready: async (page) => {
      await expect(page.getByTestId("profile-page")).toBeVisible();
      // The product-update choice (#1847), loaded, so its control is swept live.
      await expect(page.getByTestId("email-product-updates")).toBeEnabled();
    },
  },
  {
    name: "schedules",
    path: `/${ORG}/${DS}/runs/schedules`,
    ready: async (page) => {
      await expect(page.getByTestId("schedules-page")).toBeVisible();
    },
  },
  {
    // Admin-gated: the steward entry above sees the ledger only, so the
    // create form was never swept. Composed as a Salesforce pull, because
    // that is the form with the most controls: the connection, object,
    // source and mode pickers on top of the cron builder (#1610).
    name: "schedules-new-pull",
    path: `/${ORG}/${DS}/runs/schedules`,
    user: USERS.admin,
    ready: async (page) => {
      await page.getByTestId("schedule-kind").selectOption("extract");
      await expect(page.getByTestId("schedule-connection")).toBeVisible();
      await expect(page.getByTestId("schedule-source")).toBeVisible();
    },
  },
  {
    // The wizard's first step renders statically, so it sweeps flat — the
    // decision #767 asked for, recorded here: later steps are exercised by the
    // grow-your-data functional spec, and auditing step one catches the form
    // controls a user must get through first.
    name: "new-source",
    path: `/${ORG}/${DS}/sources/new`,
    ready: async (page) => {
      await expect(page.getByTestId("new-source-wizard")).toBeVisible();
    },
  },
];

test.describe("accessibility", () => {
  for (const screen of SCREENS) {
    test(`${screen.name} has no serious axe violations`, async ({ page, isMobile }) => {
      test.skip(
        isMobile && !screen.anonymous,
        "app screens share their desktop DOM; marketing also checks phone composition",
      );
      // Reduced motion, for two reasons that happen to agree.
      //
      // The correctness one: an accessibility audit should scan the state a
      // reduced-motion user sees, and `globals.css` clamps every animation to
      // 0.01ms under this preference so "the end state is simply there".
      //
      // The flake one, which is how it was found: `animations: "disabled"` in
      // the Playwright config applies only to `toHaveScreenshot`, not to an
      // axe scan. So axe could sample the dashboard's DQ tiles mid
      // `animate-fade-in`, while the text was still semi-transparent, and
      // report four colour-contrast violations against markup that is
      // compliant once the fade completes. Measured at roughly one run in two
      // on an unchanged test — in a REQUIRED check, so it was failing other
      // people's PRs for a reason their diffs could not explain.
      await page.emulateMedia({ reducedMotion: "reduce" });
      // The sweep logs in before every screen except the ones that set
      // `anonymous`, which is all a route reachable without a session needs:
      // the flag, not a change here. (This comment described the pre-flag
      // behaviour for long enough that the frontend-testing skill copied it.)
      if (screen.name === "contact") {
        await page.route("**/api/contact", (route) => route.fulfill({ json: { enabled: true } }));
      }
      if (!screen.anonymous) await login(page, screen.user ?? USERS.steward);
      if (screen.google) {
        await chooseGoogleAccount(page.context(), screen.google);
        await page.goto("/api/auth/sso/google/start");
      }
      await page.goto(screen.path);
      await screen.ready(page);
      const tags = ["wcag2a", "wcag2aa"];
      if (screen.anonymous) tags.push("wcag21a");
      const results = await new AxeBuilder({ page }).withTags(tags).analyze();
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
  }
});
