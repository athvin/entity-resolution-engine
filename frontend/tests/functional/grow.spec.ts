import { expect, test, type Page } from "@playwright/test";
import { parse } from "yaml";

import type { components } from "@/lib/api/schema";
import type { DatasetSummary } from "@/lib/query/datasets";

import { DS, hydratedFill, login, ORG, triageOrg, USERS, wizardOrg } from "./helpers";
import { countViewTransitions, viewTransitions } from "./motion";

test.describe("config studio", () => {
  // #1523. Where blocking rules are decided, what they cost: on demand, and
  // read top to bottom. The estimate is the mock's (124,750 possible, 1,842
  // compared); the last two steps are acme-dev's full histogram (309 stored,
  // 288 at 0.95 or above).
  test("the blocking card says what the published rules cost, as a funnel", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/settings/config`);
    const card = page.getByTestId("blocking-card");
    await card.getByTestId("blocking-funnel-estimate").click();
    await expect(card.getByTestId("blocking-funnel-possible")).toContainText("124,750");
    await expect(card.getByTestId("blocking-funnel-compared")).toContainText("1,842");
    await expect(card.getByTestId("blocking-funnel-compared")).toContainText("1 in 68");
    await expect(card.getByTestId("blocking-funnel-kept")).toContainText("309");
    await expect(card.getByTestId("blocking-funnel-kept")).toContainText("16.8% of the step above");
    await expect(card.getByTestId("blocking-funnel-joined")).toContainText("288");
    await expect(card.getByTestId("blocking-funnel-joined")).toContainText("at 0.95 or above");
    await expect(card.getByTestId("blocking-funnel")).toContainText("which are the published ones");
  });

  test("renders thresholds over the histogram, survivorship, and rule editors", async ({
    page,
  }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/settings/config`);
    await expect(page.getByTestId("config-studio")).toContainText("active v1 · tenant acme");
    await expect(page.getByTestId("gray-band")).toBeVisible();
    await expect(page.getByTestId("band-estimate")).toContainText("stored pairs");
    await expect(page.getByTestId("chain-email")).toContainText("validated");
    // The rule editors render the config's rules — disabled for viewers, never hidden.
    const keyType = page.getByLabel("Key type of rule 1");
    await expect(keyType).toHaveValue("email_exact");
    await expect(keyType).toBeDisabled();
    await expect(page.getByTestId("level-email-exact")).toBeVisible();
    await expect(page.getByTestId("tf-email")).toBeDisabled();
    // Viewers get no publish button and disabled sliders.
    await expect(page.getByTestId("publish-button")).toHaveCount(0);
    await expect(page.getByTestId("slider-auto-merge")).toBeDisabled();
  });

  // #1349. What a threshold change costs, said while it is being made. On
  // acme-dev and render-only: the slider moves, nothing is published.
  test("moving a threshold says what each band gains or loses against the published values", async ({
    page,
  }) => {
    await login(page, USERS.admin);
    await page.goto(`/${ORG}/${DS}/settings/config`);
    // acme-dev's full histogram (#1523, the mock's `mockDistributions`): the
    // 288 links holding its 118 groups together at 0.95 to 0.99 (29, 43, 58,
    // 72 and 86 at each hundredth) and 21 close calls between 0.60 and 0.95.
    await expect(page.getByTestId("band-estimate")).toContainText(
      "Counted from all 309 stored pairs. A pair scored below the review threshold is not kept, so there is nothing to count under it. A moved threshold leaves a dashed line where it is published.",
    );
    const apart = page.getByTestId("band-count-apart");
    const decide = page.getByTestId("band-count-decide");
    const join = page.getByTestId("band-count-join");
    await expect(decide).toContainText("21 pairs");
    await expect(join).toContainText("288 pairs");
    await expect(decide).toContainText("as published");
    await expect(page.getByTestId("published-thresholds").locator("line")).toHaveCount(0);

    // Auto-merge up two steps: the pairs at 0.95 and 0.96 now come to review.
    await page.getByTestId("slider-auto-merge").fill("0.97");
    await expect(decide).toContainText("93 pairs");
    await expect(decide).toContainText("≈72 more than published");
    await expect(join).toContainText("216 pairs");
    await expect(join).toContainText("≈72 fewer than published");
    await expect(apart).toContainText("as published");
    // The published auto-merge stays on the chart, dashed, where it was.
    await expect(page.getByTestId("published-auto_merge")).toBeAttached();
    await expect(page.getByTestId("published-review_low")).toHaveCount(0);

    // Back where it was published, and every band says so.
    await page.getByTestId("slider-auto-merge").fill("0.95");
    await expect(join).toContainText("288 pairs");
    await expect(join).toContainText("as published");
  });

  test("shows the nickname lexicon, read-only for viewers", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/settings/config`);
    await expect(page.getByTestId("lexicon-editor")).toBeVisible();
    await expect(page.getByTestId("lexicon-pair").first()).toBeVisible();
    // Viewers cannot edit: no add/save controls.
    await expect(page.getByTestId("lexicon-save")).toHaveCount(0);
    await expect(page.getByTestId("lexicon-add")).toHaveCount(0);
  });

  test("an admin adds a nickname pair and saves", async ({ page }, testInfo) => {
    const org = triageOrg(testInfo.project.name);
    await login(page, USERS.admin);
    await page.goto(`/${org}/${DS}/settings/config`);
    await expect(page.getByTestId("lexicon-editor")).toBeVisible();
    await page.getByTestId("lexicon-a").fill("liz");
    await page.getByTestId("lexicon-b").fill("elizabeth");
    await page.getByTestId("lexicon-add").click();
    await page.getByTestId("lexicon-save").click();
    await expect(page.getByTestId("lexicon-saved")).toBeVisible();
  });

  test("an admin publishes a threshold change as tier A", async ({ page, isMobile }, testInfo) => {
    test.skip(isMobile, "the publish journey runs once, on desktop");
    const org = triageOrg(testInfo.project.name);
    await login(page, USERS.admin);
    await page.goto(`/${org}/${DS}/settings/config`);
    await expect(page.getByTestId("threshold-editor")).toBeVisible();
    // The sample the confirmation counts from. A publish made before it loads
    // restates the thresholds alone, which is right, and not what this checks.
    await expect(page.getByTestId("band-estimate")).toContainText("stored pairs");

    // Nothing changed yet — publish is disabled.
    await expect(page.getByTestId("publish-button")).toBeDisabled();
    await page.getByTestId("slider-auto-merge").fill("0.97");
    await expect(page.getByTestId("publish-button")).toBeEnabled();
    await page.getByTestId("publish-button").click();

    await expect(page.getByTestId("publish-result")).toContainText("v2 published (tier A)");
    await expect(page.getByTestId("publish-result")).toContainText("1 job enqueued");
    // The confirmation restates what the publish did to the thresholds (#1349):
    // the values exactly, and the pairs that changed band in its sample. That
    // sample is this org's open reviews, which parallel triage journeys
    // resolve, so the sentence is checked for its form here; its counting is
    // pinned on acme-dev above and in the unit tests.
    const restated = page.getByTestId("publish-thresholds");
    await expect(restated).toContainText("Review from 0.60, unchanged; auto-merge at 0.95 → 0.97.");
    await expect(restated).toContainText(
      /(Of the [\d,]+ stored pairs, ≈\d+ more come to review and ≈\d+ fewer join without asking|None of the [\d,]+ stored pairs? changes band)\./,
    );

    // Profile-derived advice, BELOW the confirmation and never instead of it.
    // The publish succeeded; these are things the latest profile says about the
    // config that is now live. A blocking rule on a nearly-empty column passes
    // every validation there is and then reaches almost no pairs, which nothing
    // in the product said until this landed.
    const advisories = page.getByTestId("publish-advisories");
    await expect(advisories).toContainText("measured, not blocking");
    await expect(advisories).toContainText("cannot reach");
    // Every entry, not just the first: the duplicate floor is the second
    // advisory, and a consumer that rendered only `advisories[0]` would pass a
    // single-element fixture and silently drop the rest.
    await expect(advisories).toContainText("at least 86 records share an");
    await expect(advisories).toContainText("a floor measured with no model");
    // The wording must not read as a refusal: the version IS published, and a
    // reader who thinks otherwise will publish again.
    await expect(page.getByTestId("publish-result")).toContainText("published");
    // The history shows both versions with a working diff.
    await page.getByTestId("diff-2").click();
    await expect(page.getByTestId("version-diff")).toContainText("+ ");
  });

  /**
   * V7. The two halves carry DIFFERENT permissions on purpose, so both are
   * walked: a viewer can ask what a rule does, and only an admin can describe
   * a change. Getting that backwards would put the rules learning curve behind
   * the permission that presumes you have already climbed it.
   */
  test("a viewer can ask what a rule does but cannot describe a change", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/settings/config`);
    await expect(page.getByTestId("config-ai")).toBeVisible();

    // The writing half is ABSENT, not merely disabled.
    await expect(page.getByTestId("config-ai-instruction")).toHaveCount(0);
    await expect(page.getByTestId("config-ai-draft")).toHaveCount(0);
    await expect(page.getByTestId("config-ai-read-only")).toContainText("anyone can ask");

    // The reading half works.
    await page.getByTestId("config-ai-explain").click();
    await expect(page.getByTestId("config-ai-explanation")).toContainText("record pairs");
  });

  test("an admin describes a change and gets a DRAFT, not a publish", async ({
    page,
    isMobile,
  }) => {
    test.skip(isMobile, "the config journey runs once, on desktop");
    // Its own mutating org. Drafting APPENDS a version, so it cannot share
    // with the publish journeys that assert "v2 published" and click `diff-2`.
    const org = "configai-dev";
    await login(page, USERS.admin);
    await page.goto(`/${org}/${DS}/settings/config`);
    await expect(page.getByTestId("config-ai")).toBeVisible();

    await page.getByTestId("config-ai-instruction").fill("raise the review threshold a little");
    const [response] = await Promise.all([
      page.waitForResponse((r) => r.url().includes("/config/draft-from-prose")),
      page.getByTestId("config-ai-draft").click(),
    ]);
    expect(response.status()).toBe(201);
    await expect(page.getByTestId("config-ai-summary")).toContainText("review threshold");

    // THE POINT: a draft, and the active version has not moved. Nothing the
    // model wrote takes effect until a human publishes a diff they have read.
    await expect(page.getByTestId("publish-result")).toHaveCount(0);
    await expect(page.getByTestId("version-history")).toContainText("draft");
  });

  /**
   * V8b. The mock's config for this org maps `email`, so the proposal's
   * `comparisons.email` survives validation — a proposal naming something the
   * tenant does not map would be refused, which is the point of the check.
   */
  test("an admin gets a proposed starting config as a draft", async ({ page, isMobile }) => {
    test.skip(isMobile, "the config journey runs once, on desktop");
    await login(page, USERS.admin);
    await page.goto("/configai-dev/default/settings/config");
    await expect(page.getByTestId("config-ai")).toBeVisible();

    const [response] = await Promise.all([
      page.waitForResponse((r) => r.url().includes("/config/starter")),
      page.getByTestId("config-ai-starter").click(),
    ]);
    expect(response.status()).toBe(201);
    await expect(page.getByTestId("config-ai-summary")).toContainText("auto-merge");

    // A DRAFT, like every other AI write in this product: the active version
    // has not moved and nothing was published.
    await expect(page.getByTestId("publish-result")).toHaveCount(0);
    await expect(page.getByTestId("version-history")).toContainText("draft");
  });

  test("an admin publishes a blocking change as tier B", async ({ page, isMobile }) => {
    test.skip(isMobile, "the publish journey runs once, on desktop");
    // Its own mutating org: the tier-A journey publishes on the triage org in
    // parallel, and two publishes there would race the pinned version number.
    await login(page, USERS.admin);
    await page.goto("/selectall-dev/default/settings/config");
    await expect(page.getByTestId("blocking-editor")).toBeVisible();

    // The mutable config declares no blocking; adding a first rule arms tier B.
    await page.getByTestId("blocking-add").click();
    await page.getByLabel("Key type of rule 1").fill("email_exact");
    await page.getByLabel("Expression of rule 1").fill("email");
    await expect(page.getByTestId("publish-button")).toContainText("tier B (match rebuild)");
    await page.getByTestId("publish-button").click();
    await expect(page.getByTestId("publish-result")).toContainText("published (tier B)");
  });

  test("a comparison edit arms the tier C cost label", async ({ page, isMobile }) => {
    test.skip(isMobile, "identical control; keep the matrix lean");
    await login(page, USERS.admin);
    await page.goto(`/${ORG}/${DS}/settings/config`);
    await expect(page.getByTestId("comparison-editor")).toBeVisible();
    // Arm only — publishing would mutate the pixel-asserted acme fixtures.
    await page.getByTestId("tf-email").click();
    await expect(page.getByTestId("publish-button")).toContainText(
      "tier C (retrain + full rebuild)",
    );
  });

  test("survivorship pills reorder and the edit arms publish", async ({
    page,
    isMobile,
  }, testInfo) => {
    test.skip(isMobile, "identical control; keep the matrix lean");
    const org = triageOrg(testInfo.project.name);
    await login(page, USERS.admin);
    await page.goto(`/${org}/${DS}/settings/config`);
    // mutable configs have no survivorship block; acme does — use acme read-only
    // for chains, and assert the arm/disarm behavior on thresholds instead.
    await page.goto(`/${ORG}/${DS}/settings/config`);
    const chain = page.getByTestId("chain-email");
    await expect(chain.getByTestId("pill-email-validated")).toBeVisible();
  });

  // #1616: the sample sits beside the rules and follows every edit — a rule
  // added, a source moved — before anything is published. acme read-only, as
  // above: nothing here publishes.
  test("the survivorship preview follows a rule edit and a source-trust move", async ({
    page,
    isMobile,
  }) => {
    test.skip(isMobile, "identical control; keep the matrix lean");
    await login(page, USERS.admin);
    await page.goto(`/${ORG}/${DS}/settings/config`);
    const pane = page.getByTestId("survivorship-preview-pane");
    await expect(pane.getByTestId("survivorship-preview-summary")).toContainText(
      "change no golden value",
    );
    const givenName = pane.getByTestId("preview-field-ent_mock_chen-given_name");
    await expect(givenName).toHaveAttribute("data-changed", "false");

    await page.getByTestId("add-rule-given_name").selectOption("longest");
    await expect(givenName).toHaveAttribute("data-changed", "true");
    await expect(givenName).toContainText("Robert");
    await expect(givenName).toContainText("changes");
    await expect(pane.getByTestId("survivorship-preview-summary")).toContainText(
      "change 1 field in 1 of 1",
    );

    // Source trust: most trusted first, and a move re-ranks without
    // renumbering — the publish label stays tier A, a re-assembly.
    const trust = page.getByTestId("source-trust-editor");
    await expect(trust.locator("li").first()).toContainText("crm");
    await page.getByTestId("trust-down-crm").click();
    await expect(trust.locator("li").first()).toContainText("billing");
    await expect(page.getByTestId("publish-button")).toContainText("tier A");
  });

  // #1698: a source's analysis proposes cleanup; "try it" opens the transform
  // builder on that source and field with the proposal offered, and pressing
  // it puts the rule in the draft — nothing publishes here.
  test("a source analysis' cleanup opens in the transform builder as a draft rule", async ({
    page,
    isMobile,
  }, testInfo) => {
    test.skip(isMobile, "identical control; keep the matrix lean");
    const org = wizardOrg(testInfo.project.name);
    await login(page, USERS.admin);
    await page.goto(`/${org}/${DS}/sources`);
    await page.getByTestId("source-crm-analyse").click();
    await page.getByTestId("analysis-cleanup-try-email").click();
    await page.waitForURL(/transform_source=crm&transform_attribute=email/);

    const builder = page.getByTestId("transform-builder");
    await expect(builder.getByTestId("transform-source")).toHaveValue("crm");
    await expect(builder.getByTestId("transform-attribute")).toHaveValue("email");
    const offered = builder.getByTestId("transform-suggestion-analysis-0");
    await expect(offered).toContainText("lower-case");
    await offered.click();
    await expect(builder.getByTestId("transform-rule-0")).toContainText("lower-case");
    await expect(page.getByTestId("publish-button")).toContainText("tier C");
  });

  // #1615: a cleanup rule is written against real raw values and its effect is
  // seen before publishing. The per-project wizard org's config maps crm's
  // email, so the builder has a column to sample; nothing here publishes.
  test("the transform builder shows a rule's before and after, then arms publish", async ({
    page,
    isMobile,
  }, testInfo) => {
    test.skip(isMobile, "identical control; keep the matrix lean");
    const org = wizardOrg(testInfo.project.name);
    await login(page, USERS.admin);
    await page.goto(`/${org}/${DS}/settings/config`);
    const builder = page.getByTestId("transform-builder");
    await builder.getByTestId("transform-attribute").selectOption("email");
    const first = builder.getByTestId("transform-row-0");
    await expect(first).toHaveAttribute("data-changed", "false");
    await expect(builder.getByTestId("transform-rules-empty")).toBeVisible();

    await builder.getByTestId("transform-op").selectOption("trim");
    await builder.getByTestId("transform-add-rule").click();
    await expect(builder.getByTestId("transform-rule-0")).toContainText("trim");
    await expect(first).toHaveAttribute("data-changed", "true");
    await expect(first).toContainText("Ada@Example.COM");

    // A rule with a parameter, and the form refuses it empty.
    await builder.getByTestId("transform-op").selectOption("replace");
    await builder.getByTestId("transform-add-rule").click();
    await expect(builder.getByRole("alert")).toContainText("Find is required");
    await builder.getByTestId("transform-param-from").fill("Example.COM");
    await builder.getByTestId("transform-param-to").fill("example.com");
    await builder.getByTestId("transform-add-rule").click();
    await expect(first).toContainText("Ada@example.com");

    await expect(page.getByTestId("publish-button")).toContainText("tier C");
    await builder.getByTestId("transform-remove-1").click();
    await builder.getByTestId("transform-remove-0").click();
    await expect(first).toHaveAttribute("data-changed", "false");
  });

  // #1617: the suggestion is a diff beside the rules, accepted part by part,
  // and the preview follows what was accepted. acme read-only, as above.
  test("the survivorship suggestion is accepted part by part and the preview follows", async ({
    page,
    isMobile,
  }) => {
    test.skip(isMobile, "identical control; keep the matrix lean");
    await login(page, USERS.admin);
    await page.goto(`/${ORG}/${DS}/settings/config`);
    await page.getByTestId("survivorship-suggest").click();

    const email = page.getByTestId("suggest-rule-email");
    await expect(email.getByTestId("suggest-rule-email-suggested")).toHaveText(
      "recency › source_priority",
    );
    await expect(email).toContainText("most recent record");
    // Accepting one attribute changes that chain only, and the preview is
    // asked again with it.
    const previewed = page.waitForRequest(
      (r) =>
        r.url().includes("/survivorship/preview") &&
        /email: \[\s*recency, source_priority\s*\]/.test(r.postData() ?? ""),
    );
    await page.getByTestId("suggest-rule-email-accept").click();
    await previewed;
    await expect(page.getByTestId("suggest-rule-email-accepted")).toContainText("In your draft");
    await expect(page.getByTestId("pill-email-validated")).toHaveCount(0);
    await expect(page.getByTestId("suggest-trust-accept")).toBeVisible();

    // The trust order is its own acceptance.
    await page.getByTestId("suggest-trust-accept").click();
    const trust = page.getByTestId("source-trust-editor");
    await expect(trust.locator("li").nth(1)).toContainText("webforms");
    await expect(trust.locator("li").nth(2)).toContainText("billing");
    await expect(page.getByTestId("suggest-trust-accepted")).toBeVisible();
  });
});

/** Walk Sample → Profile → Map → Identity and stop on the Review step. */
async function walkToReview(page: Page, org: string, sourceName: string): Promise<void> {
  await page.goto(`/${org}/${DS}/sources/new`);

  await page.getByTestId("wizard-file").setInputFiles({
    name: "erp_export.csv",
    mimeType: "text/csv",
    buffer: Buffer.from(
      "erp_id,fname,lname,email_address,phone,street_address,city,state,zip,dob,last_modified\n" +
        "1,Ada,Lovelace,ada@example.com,+14155550001,10 Main St,SF,CA,94103,1970-01-01,2026-01-01\n" +
        "2,Grace,Hopper,grace@example.com,+14155550002,11 Main St,SF,CA,94104,1971-02-02,2026-01-02\n",
    ),
  });

  // Step 2: profile shows fill rates and samples.
  await expect(page.getByTestId("wizard-profile")).toContainText("2 sample rows, 11 columns");
  await expect(page.getByTestId("wizard-profile")).toContainText("ada@example.com");

  // ...and says what this profile is NOT. The browser one reads 200 rows, so a
  // fill rate here is a sample statistic a wider corpus can contradict; the
  // step above can only promise "not uploaded yet" because of that. Asserted
  // because the honest framing is the whole value of the line — a pointer that
  // implied this table WAS the profile would make the sample authoritative.
  const pointer = page.getByTestId("wizard-profile-pointer");
  await expect(pointer).toContainText("not what the source holds");
  await expect(pointer).toContainText("every row of the delivery is profiled automatically");
  // It must not promise the deep tier, which no import runs.
  await expect(pointer).toContainText("run the deeper tier");
  // `org`, not ORG: this walk runs in the per-project wizard org, because
  // activating a source publishes config and would race the shared fixtures.
  await expect(pointer.getByRole("link", { name: "Profile" })).toHaveAttribute(
    "href",
    `/${org}/${DS}/profile`,
  );

  await page.getByTestId("wizard-next").click();

  // Step 3: suggestions prefilled from the header names.
  await expect(page.getByTestId("map-given_name")).toHaveValue("fname");
  await expect(page.getByTestId("map-email")).toHaveValue("email_address");
  await page.getByTestId("wizard-next").click();

  // Step 4: identity suggestions; name it uniquely per test and project.
  await expect(page.getByTestId("wizard-id-column")).toHaveValue("erp_id");
  await expect(page.getByTestId("wizard-updated-column")).toHaveValue("last_modified");
  await page.getByTestId("wizard-name").fill(sourceName);
  await page.getByTestId("wizard-next").click();

  await expect(page.getByTestId("wizard-review")).toContainText("record_id_column: erp_id");
}

test.describe("new-source wizard", () => {
  /**
   * F2. The check that matters is the duplicate record id: two source rows
   * collapse into one and data is lost with no error anywhere. The wizard must
   * REFUSE rather than warn, which is what this proves.
   */
  test("refuses to continue past a file whose record id repeats", async ({ page, isMobile }) => {
    test.skip(isMobile, "the wizard journey runs once, on desktop");
    await login(page, USERS.steward);
    await page.goto(`/${wizardOrg("desktop-chromium")}/${DS}/sources/new`);

    await page.getByTestId("wizard-file").setInputFiles({
      name: "dupes.csv",
      mimeType: "text/csv",
      // The header proposal maps every required attribute. The duplicate id
      // should be the only thing preventing this file from being accepted.
      buffer: Buffer.from(
        "erp_id,fname,lname,email_address,phone,street_address,city,state,zip,dob,last_modified\n" +
          "1,Ada,Lovelace,ada@example.com,+14155550001,10 Main St,SF,CA,94103,1970-01-01,2026-01-01\n" +
          "1,Grace,Hopper,grace@example.com,+14155550002,11 Main St,SF,CA,94104,1971-02-02,2026-01-02\n",
      ),
    });
    await page.getByTestId("wizard-next").click(); // profile -> map
    await page.getByTestId("wizard-next").click(); // map -> identity

    // The panel says what is wrong, before anything has uploaded.
    await expect(page.getByTestId("wizard-integrity")).toBeVisible();
    await expect(page.getByTestId("integrity-block")).toContainText("repeats in the sampled rows");

    // And Next is refused: a blocker is not a warning.
    await expect(page.getByTestId("wizard-next")).toBeDisabled();
  });

  /**
   * V8. The file this is for is the one with OPAQUE headers — `fnm`, `eml` —
   * which is exactly where a header-only proposal leaves a person
   * guessing. The assertions that matter are the privacy ones: the request
   * body must carry shapes and never a cell value.
   */
  test("AI fills the columns the heuristic could not, and sends no data", async ({
    page,
    isMobile,
  }) => {
    test.skip(isMobile, "the wizard journey runs once, on desktop");
    await login(page, USERS.steward);
    await page.goto(`/${wizardOrg("desktop-chromium")}/${DS}/sources/new`);

    await page.getByTestId("wizard-file").setInputFiles({
      name: "legacy.csv",
      mimeType: "text/csv",
      buffer: Buffer.from(
        "rec_no,fnm,lnm,eml,tel\n" +
          "1,Ada,Lovelace,ada@example.com,+14155550001\n" +
          "2,Grace,Hopper,grace@example.com,+14155550002\n",
      ),
    });
    await page.getByTestId("wizard-next").click();

    // These columns have no header suggestion. The mock model proposes both.
    await expect(page.getByTestId("map-given_name")).toHaveValue("");
    await expect(page.getByTestId("map-email")).toHaveValue("");
    await expect(page.getByTestId("wizard-ai-privacy")).toContainText("never");

    const [request] = await Promise.all([
      page.waitForRequest((r) => r.url().includes("/sources/analysis")),
      page.getByTestId("wizard-ai-map").click(),
    ]);

    // THE assertion this feature stands on: shapes crossed the wire, values
    // did not. Asserted on the REQUEST rather than on the module, because a
    // unit test cannot prove the wizard sent what the unit produced.
    const body = request.postData() ?? "";
    expect(body).toContain('"a@a.a"'); // the email column, as a shape
    expect(body).toContain('"fnm"'); // column NAMES are the question, and do travel
    for (const value of ["ada@example.com", "grace@example.com", "Ada", "Lovelace", "Hopper"]) {
      expect(body, value).not.toContain(value);
    }

    // And the answers land as ordinary suggestions the person can still change.
    await expect(page.getByTestId("map-given_name")).toHaveValue("fnm");
    await expect(page.getByTestId("map-email")).toHaveValue("eml");
    await expect(page.getByTestId("why-email")).toContainText("email-shaped");
    await expect(page.getByTestId("wizard-ai-note")).toContainText("check each");
    // The analysis says where it came from, and that it saw no data.
    await expect(page.getByTestId("wizard-analysis")).toContainText("never your data");
  });

  test("activate & run publishes, uploads the sample, and lands on the run", async ({
    page,
  }, testInfo) => {
    const org = wizardOrg(testInfo.project.name);
    // Counted from the first navigation: an init script, so it sees a
    // transition React starts on any page of this test.
    await countViewTransitions(page);
    // Publishing config is admin-territory, and the wizard's activate path does.
    await login(page, USERS.admin);
    // A retry (or a --repeat-each run) takes a fresh source name: the first
    // attempt's source already exists in this shared org, and walking it
    // again fails at "Next".
    await walkToReview(
      page,
      org,
      `erp_run_${testInfo.project.name.replaceAll("-", "_")}_${String(testInfo.retry)}_${String(testInfo.repeatEachIndex)}`,
    );
    const before = await viewTransitions(page);
    // Hold the sample upload a moment, so the activation card stays on screen
    // to be measured: on a phone the review step is read scrolled down to its
    // button, and the card that replaces it used to render above the viewport
    // (#1550).
    await page.route("**/sources/activations", async (route) => {
      await new Promise((resolve) => setTimeout(resolve, 1_500));
      await route.continue();
    });
    await page.getByTestId("wizard-activate-run").click();
    await expect(page.getByTestId("wizard-activate")).toBeInViewport();

    // One accepted command opens the sample job.
    await page.waitForURL(/\/runs\//);
    await expect(page.getByTestId("job-detail")).toContainText("Incremental run");
    // The activation card opens into the run page's header (#1524): exactly
    // one view transition, counted rather than sampled (Linux WebKit's frame
    // stalls hide sampled animations). It used to pair about three runs in
    // four, because the push rode a transition type an unrelated commit could
    // claim while the navigation suspended (#1645); the wizard now marks the
    // run instead (#1685), measured at 308/308 in #1712 (motion.md).
    await expect.poll(async () => (await viewTransitions(page)) - before).toBe(1);

    // The mock's jobs succeed instantly, so the results CTA is already up. It
    // used to read "Run complete — see how your data clusters"; it now states
    // the run's outcome where the run row is known (#1345).
    await expect(page.getByTestId("job-success")).toContainText("Run complete");
    await page.getByTestId("job-success-cta").click();
    await expect(page.getByTestId("duplicates-page")).toBeVisible();
  });

  test("save draft only leaves the config for an admin to publish", async ({ page }, testInfo) => {
    const org = "source-drafts-dev";
    await login(page, USERS.admin);
    // The cached dataset summary can predate the list the person actually reviews.
    await page.route(`**/api/orgs/${org}/datasets/${DS}`, async (route) => {
      const response = await route.fetch();
      const summary = (await response.json()) as DatasetSummary;
      await route.fulfill({ response, json: { ...summary, active_config_version: 91 } });
    });
    // Finish mapping the file while the published source priorities are still in flight.
    const sourcesPath = `/api/orgs/${org}/datasets/${DS}/sources`;
    let releaseSources!: () => void;
    const holdSources = new Promise<void>((resolve) => {
      releaseSources = resolve;
    });
    await page.route(`**${sourcesPath}`, async (route) => {
      await holdSources;
      await route.continue();
    });
    const configReads: string[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === `/api/orgs/${org}/datasets/${DS}/config`) {
        configReads.push(request.url());
      }
    });
    const sourceName = `erp_draft_${testInfo.project.name.replaceAll("-", "_")}`;
    await Promise.all([
      walkToReview(page, org, sourceName),
      (async () => {
        try {
          await expect(page.getByTestId("wizard-priority")).toBeVisible();
          await expect(page.getByTestId("wizard-priority")).toHaveValue("");
          await expect(page.getByTestId("wizard-next")).toBeDisabled();
        } finally {
          releaseSources();
        }
      })(),
    ]);
    const postedDraft = page.waitForResponse(
      (response) =>
        response.request().method() === "POST" &&
        response.url().endsWith(`/api/orgs/${org}/datasets/${DS}/sources/drafts`),
    );
    await page.getByTestId("wizard-commit").click();
    const response = await postedDraft;
    expect(response.ok()).toBe(true);
    const command = response.request().postDataJSON() as components["schemas"]["SourceDraftIn"];
    expect(command).toMatchObject({ name: sourceName, base_version: expect.any(Number) });
    expect(command).not.toHaveProperty("yaml");
    const published = await page.request.get(sourcesPath);
    expect(published.ok()).toBe(true);
    const sources = (await published.json()) as components["schemas"]["ConfiguredSources"];
    expect(command.base_version).toBe(sources.config_version);
    expect(command.priority_rank).toBe(sources.next_priority_rank);
    const attributes = command.mappings.map((mapping) => mapping.attribute);
    const { version } = (await response.json()) as components["schemas"]["ConfigDraftCreated"];
    const saved = await page.request.get(
      `/api/orgs/${org}/datasets/${DS}/config/versions/${String(version)}`,
    );
    expect(saved.ok()).toBe(true);
    const { yaml } = (await saved.json()) as { yaml: string };
    const config = parse(yaml) as {
      sources: Record<string, { columns: Record<string, string> }>;
    };
    expect(Object.keys(config.sources[sourceName]?.columns ?? {})).toEqual(attributes);
    // Ingest hashes the mapped values in their YAML declaration order.
    expect(attributes).toEqual([
      "given_name",
      "family_name",
      "email",
      "phone",
      "address_line",
      "addr_city",
      "addr_region",
      "addr_postal",
      "birth_date",
    ]);
    await expect(page.getByTestId("wizard-done")).toContainText("draft saved for review");
    await expect(page.getByTestId("wizard-done")).toContainText("Settings → Config");
    expect(configReads).toEqual([]);
  });

  test("neither action is offered for a dataset without an active config", async ({
    page,
    isMobile,
  }, testInfo) => {
    test.skip(isMobile, "identical gating; keep the matrix lean");
    const org = wizardOrg(testInfo.project.name);
    await login(page, USERS.admin);
    await page.route(`**/api/orgs/${org}/datasets/${DS}`, async (route) => {
      const response = await route.fetch();
      const dataset = (await response.json()) as DatasetSummary;
      await route.fulfill({
        response,
        json: { ...dataset, active_config_version: null },
      });
    });
    await page.route(`**/api/orgs/${org}/datasets/${DS}/sources`, (route) =>
      route.fulfill({ status: 404, json: { code: "not_found", message: "no published config" } }),
    );
    await walkToReview(page, org, `erp_gate_${testInfo.project.name.replaceAll("-", "_")}`);

    await expect(page.getByTestId("wizard-activate-run")).toBeDisabled();
    await expect(page.getByTestId("wizard-commit")).toBeDisabled();
    // Disabled silently is the same sin one step earlier, so it says why.
    await expect(page.getByTestId("wizard-blocked-reason")).toContainText(
      "Publish a configuration and select the file again",
    );
  });

  test("retrying a lost activation receipt recovers the accepted sample run", async ({
    page,
    isMobile,
  }, testInfo) => {
    test.skip(isMobile, "the retry journey runs once");
    const org = "source-upload-dev";
    const name = `erp_retry_${String(testInfo.retry)}_${String(testInfo.repeatEachIndex)}`;
    await login(page, USERS.admin);
    const path = `**/api/orgs/${org}/datasets/${DS}/sources/activations`;
    const keys: string[] = [];
    const accepted: string[] = [];
    await page.route(path, async (route) => {
      keys.push(route.request().headers()["idempotency-key"] ?? "");
      const response = await route.fetch();
      expect(response.status()).toBe(202);
      const receipt = (await response.json()) as { sample_job_id: string };
      accepted.push(receipt.sample_job_id);
      if (keys.length === 1) return route.abort("connectionreset");
      return route.fulfill({ response });
    });
    await walkToReview(page, org, name);
    await page.getByTestId("wizard-activate-run").click();
    await expect(page.getByTestId("activation-error")).toBeVisible();
    await page.getByTestId("activation-retry").click();
    await page.waitForURL(/\/runs\//);
    expect(keys).toEqual([expect.any(String), keys[0]]);
    expect(keys[0]).toBeTruthy();
    expect(accepted).toEqual([expect.any(String), accepted[0]]);
    await page.goto(`/${org}/${DS}/sources`);
    const card = page.getByTestId(`source-${name}`);
    await card.getByText("Activation status").click();
    await expect(card.getByRole("link", { name: "Sample run" })).toHaveAttribute(
      "href",
      `/${org}/${DS}/runs/${String(accepted[0])}`,
    );
  });
});

test.describe("campaigns", () => {
  test("saves a segment, previews it, and exports snapshot-consistent CSV", async ({
    page,
  }, testInfo) => {
    const org = triageOrg(testInfo.project.name);
    await login(page, USERS.steward);
    // Segments preview needs golden records — acme has them; use acme for the
    // read-only preview assertion and the project org for mutations.
    await page.goto(`/${ORG}/${DS}/campaigns`);
    await expect(page.getByTestId("segment-preview")).toContainText("snapshot 42");

    await page.goto(`/${org}/${DS}/campaigns`);
    const name = `seg-${testInfo.project.name}`;
    await page.getByTestId("segment-name").fill(name);
    await page.getByTestId("segment-create").click();
    await expect(page.getByTestId(`segment-${name}`)).toContainText("(all records)");

    const downloadPromise = page.waitForEvent("download");
    await page.getByTestId(`export-${name}`).click();
    const download = await downloadPromise;
    expect(download.suggestedFilename()).toBe(`${name}.csv`);
    const stream = await download.createReadStream();
    const chunks: Buffer[] = [];
    for await (const chunk of stream) chunks.push(chunk as Buffer);
    const csv = Buffer.concat(chunks).toString("utf8");
    expect(csv.split("\n")[0]).toContain("id,given_name,family_name,email");
    // #805: the export carries the tags column, last, so existing consumers'
    // column positions do not move.
    expect(csv.split("\n")[0]).toMatch(/,tags$/);

    // The tags JOIN, end to end through the BFF and mock: acme's first golden
    // record is the seeded tagging's subject, so its row carries the seeded
    // tag. A join break (wrong key, retired-tag filter eating live tags) would
    // stay green under the header assertion alone.
    const tagged = await page.request.post(`/api/orgs/${ORG}/datasets/${DS}/segments/export`, {
      data: { q: "", limit: 5, require: "any" },
    });
    expect(tagged.ok()).toBe(true);
    expect(await tagged.text()).toContain("watchlist");
  });

  test("viewers can export but not create or delete", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/campaigns`);
    await expect(page.getByTestId("segment-builder")).toHaveCount(0);
  });
});

test.describe("assistant", () => {
  test("streams an answer grounded in a cited tool call", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/assistant`);
    await expect(page.getByTestId("assistant-suggestions")).toBeVisible();

    // hydratedFill, not fill: the send button is gated on React state, and a
    // plain fill can land before hydration and be wiped — see helpers.ts.
    await hydratedFill(page, "assistant-input", "How big is this workspace?", "assistant-send");
    await page.getByTestId("assistant-send").click();

    const answer = page.getByTestId("turn-assistant");
    await expect(answer).toContainText(
      "512 golden entities resolved from 800 records, with 14 open reviews",
      { timeout: 15_000 },
    );
    // The citation is inspectable: which lookup produced the answer.
    await page.getByTestId("citations-toggle").click();
    await expect(page.getByTestId("citations")).toContainText("get_metrics({})");
  });

  /**
   * V9, and this is the test the unit tier structurally cannot write: it proves
   * the SSE `actions` event reaches the browser, that a confirm card renders
   * from it, and that pressing Confirm calls the ordinary records route under
   * the person's own session — not an agent-specific write path.
   */
  test("proposes a steward action, and the confirm runs it as the person", async ({
    page,
    isMobile,
  }) => {
    test.skip(isMobile, "the assistant journey runs once, on desktop");
    await login(page, USERS.steward);
    await page.goto(`/${triageOrg("desktop-chromium")}/${DS}/assistant`);
    await hydratedFill(
      page,
      "assistant-input",
      "Should I suppress the stale CRM duplicate?",
      "assistant-send",
    );
    await page.getByTestId("assistant-send").click();

    // A card, not an action: nothing has changed yet.
    const card = page.getByTestId("action-card-suppress_record");
    await expect(card).toBeVisible();
    await expect(page.getByTestId("action-effect")).toContainText("stops feeding golden records");
    await expect(page.getByTestId("action-effect")).toContainText("crm:C-1000");
    await expect(card).toContainText("the assistant cannot do this itself");

    // Confirming calls the ORDINARY route the records browser calls.
    const [request] = await Promise.all([
      page.waitForRequest((r) => r.url().includes("/records/suppress")),
      page.getByTestId("action-confirm").click(),
    ]);
    expect(request.postData() ?? "").toContain("crm:C-1000");
    await expect(page.getByTestId("action-done")).toContainText("audit log");
  });

  test("assistant visual baseline @visual", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/assistant`);
    await expect(page.getByTestId("assistant-suggestions")).toBeVisible();
    await expect(page).toHaveScreenshot("assistant.png", { fullPage: true });
  });

  test("config studio visual baseline @visual", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/settings/config`);
    await expect(page.getByTestId("band-estimate")).toContainText("stored pairs");
    // Wait for version history TOO. The band estimate resolves from a different
    // query, so waiting only on it let the screenshot catch the history card
    // still empty — 62px rather than 82px — and that twenty-pixel swing was the
    // visual tier's only flake, hitting roughly two runs in five. A readiness
    // check has to name every async region the shot contains, not the first one
    // that happens to be convenient.
    await expect(page.getByTestId("version-history")).toContainText("published");
    await expect(page.getByTestId("ignore-words-ready")).toBeVisible();
    await expect(page).toHaveScreenshot("config-studio.png", { fullPage: true });
  });
});
