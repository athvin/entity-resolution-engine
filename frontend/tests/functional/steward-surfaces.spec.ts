import { expect, test } from "@playwright/test";

import { DS, login, ORG, ORG_MUTABLE, USERS, watchOrg } from "./helpers";
import { recordAnimations, seenAnimations } from "./motion";

test.describe("sources & imports", () => {
  test("lists configured sources from the active config", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/sources`);
    for (const source of ["crm", "billing", "webforms"]) {
      await expect(page.getByTestId(`source-${source}`)).toBeVisible();
    }
    await expect(page.getByTestId("sources-page")).toContainText("config v1");
  });

  test("receipts answer 'did my file do anything?' honestly", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/sources`);
    const receipts = page.getByTestId("receipts");
    await expect(receipts).toContainText("webforms");
    await expect(receipts).toContainText("12"); // new
    await expect(receipts).toContainText("same file as before");
    // Newest delivery first. This route used to forward to
    // `/v1/orgs/{org}/imports`, a FORWARD keyset cursor, so `?limit=20` served
    // the OLDEST 20 receipts — past 20 ingest batches a tenant could never see
    // a new source on the panel that exists to answer whether it landed. The
    // mock hid it by serving the fixtures newest-first regardless; it now
    // mirrors each endpoint's real ordering, so `crm` (the older receipt)
    // leading this table means the panel is reading the wrong end again.
    await expect(receipts.locator("tbody tr").first()).toContainText("webforms");

    // Screening (E9b): of the records a delivery landed, how many the engine
    // already knew, how many want a decision, and how many are new.
    const screened = receipts.locator("tbody tr").first();
    await expect(screened).toContainText("9"); // already known
    await expect(screened).toContainText("2"); // to review
    // And a delivery the run never scored shows an EM DASH, not a 0 — "screened
    // and nothing matched" is a different fact from "not screened", and a zero
    // would assert the first while meaning the second.
    await expect(receipts.locator("tbody tr").nth(1)).toContainText("—");
  });

  test("auto-ingest names the exact drop path per source (E9c)", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/sources`);
    const panel = page.getByTestId("auto-ingest");
    // The path is the one thing a tenant has to get exactly right, and getting
    // it wrong is silent: the source comes from the DIRECTORY, so a file
    // dropped one level up classifies as having no source and is passed over
    // with nothing to show for it. Hence a literal path per source, not a
    // description of the convention.
    await expect(panel.getByTestId("auto-ingest-row-crm")).toContainText(
      "s3://acme-tenant-drops/tenants/acme/crm/",
    );
    await expect(panel.getByTestId("auto-ingest-row-billing")).toContainText(
      "s3://acme-tenant-drops/tenants/acme/billing/",
    );
    // A source that has landed shows WHAT was read, by key.
    await expect(panel.getByTestId("auto-ingest-row-crm")).toContainText(
      "tenants/acme/crm/2026-10-26.csv",
    );
    // One that has not shows that it has not — distinct from "read and empty",
    // which is the receipts panel's answer, not this one's.
    await expect(panel.getByTestId("auto-ingest-row-billing")).toContainText("nothing yet");

    // Viewer, deliberately: the person who dropped the file is usually not an
    // admin, and making them ask someone else whether it arrived defeats the
    // point of the panel.
    await expect(panel.getByTestId("auto-ingest-table")).toBeVisible();
  });

  test("a tenant with no bucket reads as not configured, not as broken", async ({ page }) => {
    // The STEWARD, not the viewer: `viewer@acme.dev` is not a member of
    // `fresh-dev`, and the tenant layout answers a non-member with notFound()
    // so nobody learns which orgs exist. `run-cost.spec.ts` reaches the same
    // org the same way.
    await login(page, USERS.steward);
    // `fresh-dev` has no bucket, which is every tenant until an operator points
    // the poller at one. An empty table here would read as "configured and
    // nothing has ever arrived", which is a different and alarming fact.
    await page.goto(`/fresh-dev/default/sources`);
    await expect(page.getByTestId("auto-ingest-off")).toContainText("Not configured");
    await expect(page.getByTestId("auto-ingest-table")).toHaveCount(0);
  });

  test("a steward uploads a file and the import queues", async ({ page }) => {
    await login(page, USERS.steward);
    await page.goto(`/${ORG_MUTABLE}/${DS}/sources`);
    await page.getByTestId("source-crm-file").setInputFiles({
      name: "delta.csv",
      mimeType: "text/csv",
      buffer: Buffer.from("id,email\n1,a@b.c\n"),
    });
    await expect(page.getByTestId("source-crm-status")).toContainText("queued — job");
  });

  /**
   * #1614. A delivered source — any adapter — is analysed from its latest raw
   * profile on er-server. What comes back is a proposal shown beside the
   * source: the key, the change time and the mapping, with where each came
   * from. Nothing is applied; the source's config is where it changes.
   */
  test("a steward analyses a delivered source, and nothing is applied", async ({ page }) => {
    await login(page, USERS.steward);
    await page.goto(`/${ORG_MUTABLE}/${DS}/sources`);
    const [request] = await Promise.all([
      page.waitForRequest((r) => r.url().includes("/sources/analysis")),
      page.getByTestId("source-crm-analyse").click(),
    ]);
    expect(request.postDataJSON()).toEqual({ source: "crm" });
    const proposal = page.getByTestId("source-crm-analysis").getByTestId("analysis-proposal");
    await expect(proposal).toContainText("crm_id");
    await expect(proposal).toContainText("last_modified");
    await expect(proposal.getByTestId("analysis-source")).toContainText("never your data");
  });

  test("viewers get a read-only sources page", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/sources`);
    await expect(page.getByTestId("source-crm")).toBeVisible();
    // Said once for the whole list, not on every source.
    await expect(page.getByTestId("sources-page")).toContainText(
      "importing needs the steward role",
    );
    await expect(page.getByTestId("source-crm-upload")).toHaveCount(0);
    await expect(page.getByTestId("source-crm-analyse")).toHaveCount(0);
  });

  test("sources visual baseline @visual", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/sources`);
    await expect(page.getByTestId("receipts")).toContainText("webforms");
    await expect(page).toHaveScreenshot("sources.png", { fullPage: true });
  });
});

test.describe("schedules", () => {
  test("renders the ledger with the config-owned row locked", async ({ page }) => {
    await login(page, USERS.admin);
    await page.goto(`/${ORG}/${DS}/runs/schedules`);
    await expect(page.getByTestId("schedule-run_all_incremental")).toContainText("0 6 * * *");
    const systemRow = page.getByTestId("schedule-correct");
    await expect(systemRow).toContainText("config (correction pass)");
    await expect(page.getByTestId("schedule-toggle-correct")).toBeDisabled();
  });

  test("an admin creates, disables and deletes a schedule", async ({ page, isMobile }) => {
    test.skip(isMobile, "state-mutating flow runs once, on the desktop project");
    await login(page, USERS.admin);
    await page.goto(`/${ORG_MUTABLE}/${DS}/runs/schedules`);
    await page.getByTestId("schedule-kind").selectOption("run_all_full");
    // The raw escape hatch: whatever the API accepts stays reachable.
    await page.getByTestId("cron-preset-custom").click();
    await page.getByTestId("cron-custom").fill("30 4 * * *");
    await expect(page.getByTestId("cron-preview")).toContainText("runs next:");
    await page.getByTestId("schedule-create").click();
    const row = page.getByTestId("schedule-run_all_full");
    await expect(row).toContainText("30 4 * * *");

    const toggle = page.getByTestId("schedule-toggle-run_all_full");
    await expect(toggle).toHaveAttribute("aria-checked", "true");
    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-checked", "false");

    await row.getByRole("button", { name: /Delete/ }).click();
    await expect(page.getByTestId("schedule-run_all_full")).toHaveCount(0);
  });

  test("the cron builder composes presets and previews the next fires", async ({ page }) => {
    await login(page, USERS.admin);
    await page.goto(`/${ORG_MUTABLE}/${DS}/runs/schedules`);
    // Daily is the default shape, and the composed expression is always visible.
    await expect(page.getByTestId("cron-value")).toHaveText("0 6 * * *");
    await expect(page.getByTestId("cron-preview")).toContainText("UTC");

    await page.getByTestId("cron-preset-weekly").click();
    await expect(page.getByTestId("cron-value")).toHaveText("0 6 * * 0");
    await page.getByLabel("Day of week").selectOption("3");
    await expect(page.getByTestId("cron-value")).toHaveText("0 6 * * 3");

    await page.getByTestId("cron-preset-hourly").click();
    await expect(page.getByTestId("cron-value")).toHaveText("0 * * * *");

    // An unparseable expression says so instead of pretending to schedule.
    await page.getByTestId("cron-preset-custom").click();
    await page.getByTestId("cron-custom").fill("not cron");
    await expect(page.getByTestId("cron-preview")).toContainText("not a valid 5-field cron");
  });

  test("each schedule says when it runs in words, beside its cron", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/runs/schedules`);
    const row = page.getByTestId("schedule-run_all_incremental");
    await expect(row).toContainText("Incremental run");
    await expect(page.getByTestId("schedule-words-run_all_incremental")).toHaveText(
      "every day at 06:00 UTC",
    );
    await expect(page.getByTestId("schedule-words-correct")).toHaveText(
      "every Sunday at 03:00 UTC",
    );
  });

  test("an admin schedules two Salesforce pulls that each say what they pull, then pauses and deletes them", async ({
    page,
    isMobile,
  }) => {
    test.skip(isMobile, "state-mutating flow runs once, on the desktop project");
    await login(page, USERS.admin);
    await page.goto(`/${ORG_MUTABLE}/${DS}/runs/schedules`);
    await page.getByTestId("schedule-kind").selectOption("extract");
    await expect(page.getByTestId("schedule-kind-hint")).toContainText("Salesforce object");

    // Both of the org's connections are offered: a connection is org-wide,
    // so any dataset can pull through it.
    const connection = page.getByTestId("schedule-connection");
    await expect(connection.locator("option")).toHaveText([
      "Acme production · acme.my.salesforce.com",
      "Acme sandbox · acme--uat.sandbox.my.salesforce.com",
    ]);
    await connection.selectOption({ label: "Acme sandbox · acme--uat.sandbox.my.salesforce.com" });
    await expect(page.getByTestId("schedule-source")).toHaveValue("crm");

    // A missing object is named before anything reaches the server.
    await page.getByTestId("schedule-create").click();
    await expect(page.getByTestId("new-schedule").getByRole("alert")).toHaveText(
      "name the Salesforce object to pull",
    );

    await page.getByTestId("schedule-object").fill("Contact");
    await page.getByLabel("Hour (UTC)").fill("2");
    await expect(page.getByTestId("cron-words")).toHaveText("Runs every day at 02:00 UTC");

    // The params are the ones the server's extract parser reads, and nothing else.
    const sent = page.waitForRequest(
      (request) => request.method() === "POST" && request.url().endsWith("/schedules"),
    );
    await page.getByTestId("schedule-create").click();
    expect((await sent).postDataJSON()).toEqual({
      kind: "extract",
      cron: "0 2 * * *",
      params: {
        connection_id: "01jmconn000000000000000003",
        object: "Contact",
        source: "crm",
        mode: "incremental",
      },
    });

    const row = page.getByTestId("schedule-extract");
    await expect(row).toContainText("Salesforce pull");
    await expect(page.getByTestId("schedule-words-extract")).toHaveText("every day at 02:00 UTC");
    await expect(row).toContainText("0 2 * * *");
    // The row says what it pulls (#1648): the connection by its NAME, not its id.
    await expect(row).toContainText("Contact from Acme sandbox into crm");

    // A second pull on the same dataset, the same cron, a different object
    // and connection. Before #1648 the two rendered as identical
    // "Salesforce pull" rows; now each says what it pulls.
    await connection.selectOption({ label: "Acme production · acme.my.salesforce.com" });
    await page.getByTestId("schedule-object").fill("Account");
    await page.getByTestId("schedule-mode").selectOption("full");
    await page.getByTestId("schedule-create").click();
    const pulls = page.getByTestId("schedule-extract");
    await expect(pulls).toHaveCount(2);
    const contact = pulls.filter({ hasText: "Contact from Acme sandbox into crm" });
    const account = pulls.filter({
      hasText: "Account from Acme production into crm, every record each time",
    });
    await expect(contact).toHaveCount(1);
    await expect(account).toHaveCount(1);

    const toggle = contact.getByTestId("schedule-toggle-extract");
    await expect(toggle).toHaveAttribute("aria-checked", "true");
    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-checked", "false");
    await expect(account.getByTestId("schedule-toggle-extract")).toHaveAttribute(
      "aria-checked",
      "true",
    );

    for (const pull of [contact, account]) {
      await pull.getByRole("button", { name: "Delete the Salesforce pull schedule" }).click();
      await expect(pull).toHaveCount(0);
    }
    await expect(page.getByTestId("schedule-extract")).toHaveCount(0);
  });

  test("an admin schedules a profile, then pauses and deletes it", async ({ page, isMobile }) => {
    test.skip(isMobile, "state-mutating flow runs once, on the desktop project");
    await login(page, USERS.admin);
    await page.goto(`/${ORG_MUTABLE}/${DS}/runs/schedules`);
    await page.getByTestId("schedule-kind").selectOption("profile");
    await expect(page.getByTestId("schedule-kind-hint")).toContainText("drifting");
    await expect(page.getByTestId("schedule-pull-fields")).toHaveCount(0);
    await page.getByTestId("cron-preset-weekly").click();
    await page.getByLabel("Day of week").selectOption("1");
    await expect(page.getByTestId("cron-words")).toHaveText("Runs every Monday at 06:00 UTC");

    // No params: the server's default profile is the useful scheduled one.
    const sent = page.waitForRequest(
      (request) => request.method() === "POST" && request.url().endsWith("/schedules"),
    );
    await page.getByTestId("schedule-create").click();
    expect((await sent).postDataJSON()).toEqual({ kind: "profile", cron: "0 6 * * 1" });

    const row = page.getByTestId("schedule-profile");
    await expect(row).toContainText("Data profile");
    await expect(page.getByTestId("schedule-words-profile")).toHaveText(
      "every Monday at 06:00 UTC",
    );
    const toggle = page.getByTestId("schedule-toggle-profile");
    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-checked", "false");
    await row.getByRole("button", { name: "Delete the Data profile schedule" }).click();
    await expect(page.getByTestId("schedule-profile")).toHaveCount(0);
  });

  test("with no Salesforce connection, a pull says where to add one", async ({ page }) => {
    await login(page, USERS.admin);
    // A read-only org with no connection registered.
    await page.goto(`/orgs-dev/${DS}/runs/schedules`);
    await page.getByTestId("schedule-kind").selectOption("extract");
    // The Connections page (#1608) registers one now; before it, the only
    // answer was the public API.
    await expect(
      page.getByTestId("schedule-no-connection").getByRole("link", { name: /Connections/ }),
    ).toHaveAttribute("href", "/orgs-dev/settings/connections");
    await expect(page.getByTestId("schedule-create")).toBeDisabled();
  });

  test("stewards see schedules but cannot edit", async ({ page }) => {
    await login(page, USERS.steward);
    await page.goto(`/${ORG}/${DS}/runs/schedules`);
    await expect(page.getByTestId("schedules-table")).toContainText("run_all_incremental");
    await expect(page.getByTestId("new-schedule")).toHaveCount(0);
    await expect(page.getByTestId("schedule-toggle-run_all_incremental")).toBeDisabled();
  });
});

test.describe("unmerge", () => {
  // In the project's watch org (#1346), where the split's apply job runs,
  // one task per poll of its ledger, and the split lands when it does, as on
  // the server. It used to run in acme-dev, where the mock removed the member
  // the moment Unmerge was pressed, which is the opposite of what happens.
  test("a steward splits a record out, and the split lands with its apply job", async ({
    page,
  }, testInfo) => {
    test.setTimeout(90_000);
    const org = watchOrg(testInfo.project.name);
    // A split is for good, so each attempt takes a two-record entity of its own.
    const entityId = ["01jm0e000000", "01jm0e000003", "01jm0e000006"][testInfo.retry] ?? "";
    await login(page, USERS.steward);
    await page.goto(`/${org}/${DS}/records/${entityId}`);
    await expect(page.getByTestId("entity-view")).toContainText("2 source records");

    await page.locator("[data-testid^=mark-webforms]").check();
    // Show Rust’s plan before sending the confirmation.
    await expect(page.getByTestId("split-preview")).toContainText(
      "1 record will leave this entity",
    );
    await page.getByTestId("unmerge-button").click();

    // Pressing removes nothing: the split is a lake change, and waits for its job.
    await expect(page.getByTestId("unmerge-receipt-text")).toContainText(
      "1 never-match rule written",
    );
    await expect(page.locator("[data-testid^=split-requested-webforms]")).toBeVisible();
    await recordAnimations(page);
    // Whether the departing row was kept in place with its exit class: our
    // code's half of the exit. Whether the browser then paints a frame in
    // time is the environment's (CI's Linux WebKit was measured stalling
    // ~940ms there), so this watches the DOM rather than the animation clock.
    await page.evaluate(() => {
      const watch = window as unknown as { __leavingSeen?: boolean };
      watch.__leavingSeen = false;
      new MutationObserver(() => {
        if (document.querySelector('tr[data-testid^="leaving-"].animate-row-leave')) {
          watch.__leavingSeen = true;
        }
      }).observe(document.body, { subtree: true, childList: true, attributes: true });
    });
    await expect(page.getByTestId("entity-members").locator("tbody")).toContainText("webforms");

    // The job runs; when it lands, the next read has the record gone, and both
    // the receipt and the history say so.
    await expect(page.getByTestId("unmerge-receipt-text")).toContainText("left this entity", {
      timeout: 60_000,
    });
    // The table, not the card: the receipt under it names the record that left.
    await expect(page.getByTestId("entity-members").locator("tbody")).not.toContainText("webforms");
    await expect(page.getByTestId("event-member_removed")).toContainText(
      "left when the records were re-clustered",
    );
    // The row was kept to fold away as the read showed it gone, and the
    // history line rose in.
    expect(
      await page.evaluate(() => (window as unknown as { __leavingSeen?: boolean }).__leavingSeen),
    ).toBe(true);
    await expect.poll(() => seenAnimations(page)).toContain("rise-in");
    // That exit moves the row and never fades it, so the muted text in a leaving
    // row keeps its contrast at every frame (motion.md, Trap 3). Read from the
    // shipped stylesheet, not assumed.
    const exitFades = await page.evaluate(() => {
      for (const sheet of Array.from(document.styleSheets)) {
        let rules: CSSRuleList;
        try {
          rules = sheet.cssRules;
        } catch {
          continue;
        }
        for (const rule of Array.from(rules)) {
          if (rule instanceof CSSKeyframesRule && rule.name === "row-leave") {
            return rule.cssText.includes("opacity");
          }
        }
      }
      return null;
    });
    expect(exitFades).toBe(false);
  });

  test("viewers see no unmerge controls", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/records/01jm0e000000`);
    await expect(page.getByTestId("entity-members")).toBeVisible();
    await expect(page.getByTestId("unmerge-button")).toHaveCount(0);
  });
});

test.describe("protect", () => {
  // Protect pins a record as the surviving master; unlike unmerge it does not
  // change membership, so the entity is read-shared (no mock mutation) and all
  // projects can target the same multi-member entity without racing.
  test("a steward pins a record as the surviving master", async ({ page }) => {
    await login(page, USERS.steward);
    await page.goto(`/${ORG}/${DS}/records/01jm0e000000`);
    await expect(page.getByTestId("entity-view")).toContainText("source records");
    await page.locator("[data-testid^=mark-]").first().check();
    await page.getByTestId("protect-button").click();
    await expect(page.getByTestId("protect-status")).toContainText("protected 1 record");
  });

  test("viewers see no protect controls", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/records/01jm0e000000`);
    await expect(page.getByTestId("entity-members")).toBeVisible();
    await expect(page.getByTestId("protect-button")).toHaveCount(0);
  });

  test("a multi-record selection goes as ONE request (O6)", async ({ page }) => {
    // The property, counted rather than asserted about. This used to loop one
    // request per record, and every one of them enqueues an
    // `apply_corrections` job that runs a correction pass over the WHOLE
    // corpus — so a ten-record selection queued ten full passes to express one
    // decision. Counting the requests is the only way to see that from here:
    // the UI reported "protected N records" either way.
    const calls: unknown[] = [];
    await page.route(`**/api/orgs/${ORG}/datasets/${DS}/records/protect`, async (route) => {
      calls.push(route.request().postDataJSON());
      await route.continue();
    });

    await login(page, USERS.steward);
    await page.goto(`/${ORG}/${DS}/records/01jm0e000000`);
    await expect(page.getByTestId("entity-view")).toContainText("source records");
    const marks = page.locator("[data-testid^=mark-]");
    await marks.nth(0).check();
    await marks.nth(1).check();
    await page.getByTestId("protect-button").click();
    await expect(page.getByTestId("protect-status")).toContainText("protected 2 records");

    expect(calls).toHaveLength(1);
    expect((calls[0] as { record_keys?: string[] }).record_keys).toHaveLength(2);
  });
});

test.describe("per-record actions", () => {
  for (const action of ["delete", "verify", "unmatch"] as const) {
    test(`a steward submits ${action} through the BFF`, async ({ page }) => {
      const calls: unknown[] = [];
      await page.route(`**/api/orgs/${ORG}/datasets/${DS}/records/${action}`, async (route) => {
        calls.push(route.request().postDataJSON());
        await route.continue();
      });
      await login(page, USERS.steward);
      await page.goto(`/${ORG}/${DS}/records/01jm0e000000`);
      await expect(page.getByTestId("entity-members")).toBeVisible();
      await page.locator("[data-testid^=mark-]").first().check();
      await page.getByTestId(`${action}-button`).click();
      await expect(page.getByTestId(`${action}-status`)).toContainText(
        action === "delete"
          ? "deletion queued"
          : action === "verify"
            ? "verification queued"
            : "unmatch queued",
      );
      expect(calls).toHaveLength(1);
      const body = calls[0] as { record_key?: string; record_keys?: string[] };
      if (action === "unmatch") expect(body.record_key).toBeTruthy();
      else expect(body.record_keys).toHaveLength(1);
    });

    test(`viewers cannot submit ${action}`, async ({ page }) => {
      await login(page, USERS.viewer);
      await page.goto(`/${ORG}/${DS}/records/01jm0e000000`);
      await expect(page.getByTestId("entity-members")).toBeVisible();
      await expect(page.getByTestId(`${action}-button`)).toHaveCount(0);
      const response = await page.request.post(
        `/api/orgs/${ORG}/datasets/${DS}/records/${action}`,
        {
          data: { record_key: "crm:1" },
        },
      );
      expect(response.status()).toBe(403);
    });
  }
});
