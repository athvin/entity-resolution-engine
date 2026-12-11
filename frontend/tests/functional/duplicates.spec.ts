import { expect, test } from "@playwright/test";

import { DS, framesSettled, login, ORG, USERS, watchOrg } from "./helpers";
import { recordAnimations, seenAnimations } from "./motion";

/** The duplicates uplift (design §5.3): groups with sort/filter, and the
 * probability-band browse over match_scores with per-pair evidence. */

test.describe("duplicates", () => {
  // #1523. How big the groups are, from a grouped count over the whole
  // membership: acme-dev's 512 entities, 118 of them groups holding 406 of its
  // 800 records (the mock derives the sizes from those same metrics).
  test("the groups tab says how big the groups are", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/duplicates`);
    const strip = page.getByTestId("cluster-size-strip");
    await expect(strip.getByTestId("cluster-size-2")).toContainText("59 groups");
    await expect(strip.getByTestId("cluster-size-10+")).toContainText("1 group");
    await expect(strip.getByTestId("cluster-sizes-summary")).toHaveText(
      "118 groups hold more than one record, the largest 65. 394 records matched nothing and stand alone.",
    );
  });

  test("groups tab sorts and filters by source", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/duplicates`);
    await expect(page.getByTestId("duplicate-groups")).toBeVisible();

    // The group score the server computed — the master-included average of
    // the members' attachments — rendered verbatim, never re-projected
    // client-side. The first group's edge is 0.87, so the integer is 87.
    await expect(page.getByTestId("group-confidence").first()).toHaveText("87%");

    await expect(page.getByTestId("groups-sort")).toHaveValue("members");
    await page.getByTestId("groups-sort").selectOption("name");

    // Chips render one per contributing source; pressing one narrows, pressing
    // again clears.
    const chip = page.getByTestId("source-chip-crm");
    await chip.click();
    await expect(chip).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByTestId("duplicate-groups")).toBeVisible();
    await chip.click();
    await expect(chip).toHaveAttribute("aria-pressed", "false");
  });

  test("group search and the filter bar narrow the list server-side", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/duplicates`);
    await expect(page.getByTestId("duplicate-groups")).toBeVisible();

    // The matched-on column renders the comparison fields the group's evidence
    // names (the mock alternates two field sets by group).
    await expect(page.getByTestId("matched-fields").first()).toContainText("matched on");

    // Member-record search returns the whole group and nothing else. The mock's
    // first group pairs crm:C-5000 with webforms:W-7000.
    await page.getByTestId("group-member-search").fill("crm:C-5000");
    await page.getByTestId("group-member-search-go").click();
    await expect(page.getByTestId("duplicate-groups")).toContainText("crm:C-5000");
    await expect(page.getByTestId("group-confidence")).toHaveCount(1);

    // An unknown key is an honest empty state, not an error.
    await page.getByTestId("group-member-search").fill("crm:NO-SUCH-RECORD");
    await page.getByTestId("group-member-search-go").click();
    await expect(page.getByTestId("groups-empty-filtered")).toBeVisible();
    await page.getByTestId("filters-clear").click();

    // Confidence floor: the mock's 77 groups sit at 87/91/95 repeating, so 94
    // keeps only the top band — 25 of them (groupIndex % 3 == 2).
    await page.getByTestId("filter-min-confidence").fill("94");
    await expect(page.getByTestId("group-confidence").first()).toHaveText("95%");
    await expect(page.getByTestId("group-confidence")).toHaveCount(25);
    await page.getByTestId("filters-clear").click();

    // Matched-on field: only half the groups carry evidence on `email`.
    await page.getByTestId("filter-field").selectOption("email");
    // The list remounts through its pending skeleton on every filter change;
    // wait for a settled render before counting.
    await expect(page.getByTestId("matched-fields").first()).toBeVisible();
    const emailGroups = await page.getByTestId("matched-fields").all();
    expect(emailGroups.length).toBeGreaterThan(0);
    for (const entry of emailGroups) {
      await expect(entry).toContainText("email");
    }
    await page.getByTestId("filters-clear").click();

    // Tag include/exclude: the seeded `watchlist` tag sits on the first group.
    await page.getByTestId("filter-tag").selectOption("watchlist");
    await expect(page.getByTestId("group-confidence")).toHaveCount(1);
    await expect(page.getByTestId("duplicate-groups")).toContainText("crm:C-5000");
    await page.getByTestId("filter-tag").selectOption("");
    await page.getByTestId("filter-exclude-tag").selectOption("watchlist");
    await expect(page.getByTestId("duplicate-groups")).not.toContainText("crm:C-5000");
  });

  test("the pre-merge report carries the chosen master-election policy", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/duplicates`);
    const card = page.getByTestId("pre-merge-report");
    await expect(card).toBeVisible();

    // The default is the engine's, and the copy explains it in the steward's
    // terms rather than echoing the token.
    await expect(page.getByTestId("master-policy")).toHaveValue("most_attributes");
    await expect(page.getByTestId("master-policy-copy")).toContainText(
      "the member contributing the most winning field values",
    );

    // A viewer may run it: electing a master for a report writes nothing.
    await expect(page.getByTestId("download-pre-merge")).toBeEnabled();

    // The policy must survive the trip. Read the CSV the browser downloads
    // under two policies: the mock elects a different member for `most_recent`,
    // so identical files would mean the parameter was dropped in the BFF.
    async function downloadedCsv(): Promise<string> {
      const download = await Promise.all([
        page.waitForEvent("download"),
        page.getByTestId("download-pre-merge").click(),
      ]).then(([event]) => event);
      const stream = await download.createReadStream();
      const chunks: Buffer[] = [];
      for await (const chunk of stream) chunks.push(chunk as Buffer);
      return Buffer.concat(chunks).toString("utf8");
    }

    const byAttributes = await downloadedCsv();
    expect(byAttributes.split("\n")[0]).toBe(
      "entity_id,master_key,member_count,member_records,golden_given_name,golden_family_name,golden_email,golden_phone_e164",
    );
    expect(byAttributes).toContain("crm:C-5000");
    expect(byAttributes).toContain(",Ada,Lovelace,ada.lovelace0@example.test,");

    await page.getByTestId("master-policy").selectOption("most_recent");
    await expect(page.getByTestId("master-policy-copy")).toContainText("most recently updated");
    const byRecency = await downloadedCsv();
    expect(byRecency).toContain("webforms:W-7000");
    expect(byRecency).not.toBe(byAttributes);

    // `member_records` is a list in JSON and must not break the CSV's columns.
    expect(byRecency).toContain("crm:C-5000;webforms:W-7000");
  });

  test("by-score tab narrows the band and shows the evidence", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/duplicates`);
    await page.getByTestId("tab-scores").click();
    await expect(page.getByTestId("score-band-browser")).toBeVisible();

    // The acme fixture holds 30 pairs between 0.95 and 0.99.
    await expect(page.getByTestId("score-rows").locator("> div")).toHaveCount(30);

    // Narrowing to [0.95, 0.96) keeps exactly the 0.95 pairs.
    await page.getByTestId("band-low").fill("0.95");
    await page.getByTestId("band-high").fill("0.96");
    await expect(page.getByTestId("score-rows").locator("> div")).toHaveCount(6);

    // The evidence opens on a click, and its bars grow from the axis then,
    // never before (#1352).
    await recordAnimations(page);
    expect(await seenAnimations(page)).not.toContain("bar-grow");
    await page.getByTestId("score-row-crm:C-5000").click();
    await expect(page.getByTestId("waterfall-chart")).toBeVisible();
    await expect.poll(() => seenAnimations(page)).toContain("bar-grow");
    // Viewers see the flag action disabled, never hidden.
    await expect(page.getByTestId("flag-not-a-match")).toBeDisabled();
  });

  test("the evidence opens with nothing moving under reduced motion", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/duplicates`);
    await page.getByTestId("tab-scores").click();
    await expect(page.getByTestId("score-rows").locator("> div")).toHaveCount(30);
    await recordAnimations(page);
    await page.getByTestId("score-row-crm:C-5000").click();
    await expect(page.getByTestId("waterfall-chart")).toBeVisible();
    await framesSettled(page);
    expect(await seenAnimations(page)).not.toContain("bar-grow");
  });

  // In the project's watch org (#1347), where the merge's apply job runs, one
  // task per poll of its ledger, and the entities become one when it does, as
  // on the server. Each attempt takes a fresh pair of one-record entities,
  // because a merge is for good.
  test("a steward merges two entities ad hoc, and the merge lands with its apply job", async ({
    page,
  }, testInfo) => {
    test.setTimeout(90_000);
    const org = watchOrg(testInfo.project.name);
    const attempts: readonly (readonly [string, string, string])[] = [
      ["01jm0e000001", "01jm0e000002", "Alan"],
      ["01jm0e000004", "01jm0e000005", "Donald"],
      ["01jm0e000007", "01jm0e000008", "Ada"],
    ];
    const [entityId, targetId, targetName] = attempts[testInfo.retry] ?? ["", "", ""];
    await login(page, USERS.steward);
    await page.goto(`/${org}/${DS}/records/${entityId}`);
    await expect(page.getByTestId("entity-view")).toBeVisible();

    await page.getByTestId("merge-with-button").click();
    await page.getByTestId("merge-search").fill(targetName);
    await page.getByTestId(`merge-candidate-${targetId}`).click();
    // The field-by-field compare renders before anything is written.
    await expect(page.getByTestId("merge-compare")).toContainText("Given name");
    await page.getByTestId("merge-confirm").click();

    // Confirming folds nothing: the rule is written, and the entities become
    // one when its apply job reconciles.
    await expect(page.getByTestId("merge-receipt-text")).toContainText(
      "Merge requested: an always-match rule",
    );
    await expect(page.getByTestId("entity-members").locator("tbody tr")).toHaveCount(1);
    await recordAnimations(page);

    await expect(page.getByTestId("merge-receipt-text")).toContainText("joined this entity", {
      timeout: 60_000,
    });
    await expect(page.getByTestId("entity-members").locator("tbody tr")).toHaveCount(2);
    await expect(page.getByTestId("source-record-count")).toHaveText("2 source records");
    // The arrived record rose into the list, as did the history's new line.
    await expect.poll(() => seenAnimations(page)).toContain("rise-in");
  });

  test("a steward flags a scored pair as not-a-match", async ({ page }) => {
    await login(page, USERS.steward);
    await page.goto("/selectall-dev/default/duplicates");
    await page.getByTestId("tab-scores").click();
    await expect(page.getByTestId("score-rows").locator("> div")).toHaveCount(10);

    await page.getByTestId("score-row-crm:S-6000").click();
    const [response] = await Promise.all([
      page.waitForResponse(
        (r) => r.url().includes("/assertions") && r.request().method() === "POST",
      ),
      page.getByTestId("flag-not-a-match").click(),
    ]);
    expect(response.status()).toBe(201);
    await expect(page.getByTestId("score-write-note")).toContainText("never-rule written");
  });
});
