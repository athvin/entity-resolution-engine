import { expect, test, type Page } from "@playwright/test";

import { DS, login, ORG, pipelineOrg, USERS } from "./helpers";

/**
 * A dataset's Pipeline (#1608): the sources that feed it, each on its own
 * cadence, the run, and the destinations its results go to — built from the
 * dataset's bindings (#1605) over the organisation's connections (#1604).
 * The owner's words (2026-12-05): "when you make one you should be choosing
 * and configuring as many sources as you want into one dataset and the
 * cadence it gets pulled … then we have as many egress pieces that you want".
 */

const MOCK = "http://localhost:8010";

/**
 * Put a Pipeline org back to no bindings and no webhooks, through the BFF as
 * the admin, so a retried attempt starts where the first did.
 */
async function resetPipeline(page: Page, org: string): Promise<void> {
  const bindings = await page.request.get(`/api/orgs/${org}/datasets/${DS}/bindings`);
  for (const binding of (await bindings.json()) as { id: string }[]) {
    await page.request.delete(`/api/orgs/${org}/datasets/${DS}/bindings/${binding.id}`);
  }
  const hooks = await page.request.get(`/api/orgs/${org}/webhooks`);
  for (const hook of (await hooks.json()) as { id: string }[]) {
    await page.request.delete(`/api/orgs/${org}/webhooks/${hook.id}`);
  }
}

test.describe("pipeline", () => {
  // The journeys below share their project's Pipeline org; one at a time.
  test.describe.configure({ mode: "serial" });

  test("a viewer reads the pipeline — sources in, the run, destinations out — with no controls", async ({
    page,
  }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/pipeline`);

    const crm = page.getByTestId("pipeline-source-crm");
    await expect(crm).toHaveAttribute("data-bound", "true");
    await expect(crm).toContainText("From Acme production · Salesforce");
    await expect(crm).toContainText("Contact, records changed since the last pull");
    await expect(crm.getByTestId("pipeline-source-cadence")).toHaveText("Every hour at :15");
    await expect(crm.getByTestId("pipeline-source-landed")).toContainText(
      "Last landed 23 Sep 2026 · 300 unchanged — nothing new",
    );

    // A source nothing pulls into says how it is fed instead.
    const billing = page.getByTestId("pipeline-source-billing");
    await expect(billing).toHaveAttribute("data-bound", "false");
    await expect(billing).toContainText("By upload or API push");
    await expect(billing.getByTestId("pipeline-source-landed")).toHaveText(
      "Nothing has landed yet",
    );
    // An S3 pull (#1606): the operator's bucket, converged into a connection
    // read with this system's own access, polled as files arrive.
    const webforms = page.getByTestId("pipeline-source-webforms");
    await expect(webforms).toContainText("From S3 ingest (operator) · Amazon S3");
    await expect(webforms).toContainText("s3://acme-tenant-drops/tenants/acme/webforms/*.csv");
    await expect(webforms.getByTestId("pipeline-source-cadence")).toHaveText(
      "As files arrive, checked every minute",
    );
    await expect(webforms).toContainText("12 new, 3 changed, 1 removed");

    await expect(page.getByTestId("pipeline-run-latest")).toContainText("running");
    await expect(page.getByTestId("pipeline-run-latest")).toContainText("Incremental run");

    // The file destination says how its last delivery went (#1607): refused,
    // because the bucket's role does not trust this system — what every real
    // cross-account delivery reads as until #1662 — said as a failure with its
    // reason, the way the connection's own check says it.
    const destination = page.getByTestId("pipeline-destination-01jmbind000000000000000002");
    await expect(destination).toContainText("Acme drop bucket");
    await expect(destination).toContainText("Golden records, duplicate groups");
    await expect(destination).toContainText("After every run");
    const delivery = destination.getByTestId("pipeline-destination-delivery");
    await expect(delivery).toHaveAttribute("data-state", "failed");
    await expect(delivery).toContainText("Failed");
    await expect(delivery).toContainText("Golden records, duplicate groups not delivered");
    await expect(destination.getByTestId("pipeline-destination-reason")).toContainText(
      "Access refused — The connection's role refused this system",
    );
    await expect(delivery).toContainText("Last delivery 24 Sep 2026 · run 00000002");
    await expect(delivery).toHaveAttribute("data-watched", "false");

    // The journal, one entry per run: the refused one, then the one before it
    // that went through, with where each file landed.
    await destination.getByTestId("pipeline-destination-journal-toggle").click();
    const runs = destination
      .getByTestId("pipeline-destination-journal")
      .getByTestId("pipeline-journal-run");
    await expect(runs).toHaveCount(2);
    await expect(runs.nth(0)).toContainText("Run 00000002 · after the run");
    await expect(runs.nth(0).locator('[data-state="failed"]')).toHaveCount(2);
    // One refusal stopped both kinds; its detail is printed once.
    await expect(runs.nth(0).getByText(/not authorized to perform: sts:AssumeRole/)).toHaveCount(1);
    await expect(runs.nth(1).locator('[data-state="sent"]')).toHaveCount(2);
    await expect(runs.nth(1)).toContainText("Golden records · 1,204 rows · 86.3 KB");
    await expect(runs.nth(1)).toContainText(
      "s3://acme-tenant-drops/tenants/acme/default/01jm0000000000000000000001/golden.parquet",
    );
    await expect(page.getByTestId("pipeline-webhook-01jmwh00000000000000000001")).toContainText(
      "Every dataset's events",
    );

    await expect(page.getByTestId("page-header")).toContainText(
      "3 sources · 2 pulled · 2 destinations",
    );
    for (const control of [
      "pipeline-source-add",
      "pipeline-source-change-cadence",
      "pipeline-source-remove",
      "pipeline-destination-remove",
      "pipeline-destination-deliver",
      "pipeline-add-webhook-open",
      "pipeline-add-file-open",
    ]) {
      await expect(page.getByTestId(control)).toHaveCount(0);
    }
  });

  test("an admin builds a pipeline of a Salesforce pull, an S3 pull and two webhooks, then changes it", async ({
    page,
  }, testInfo) => {
    // A form journey of a dozen steps. Linux WebKit spends 3-6 s on each
    // stable-element wait here, so the journey outlasts even 90 s on a loaded
    // runner; it runs on the two Chromium projects, phone layout included,
    // as the house's other long mutating flows run once off WebKit.
    test.skip(testInfo.project.name === "mobile-safari", "long mutating flow; Chromium covers it");
    test.setTimeout(90_000);
    const org = pipelineOrg(testInfo.project.name);
    await login(page, USERS.admin);
    await resetPipeline(page, org);
    await page.goto(`/${org}/${DS}/pipeline`);

    // crm: an hourly pull of Accounts from one Salesforce org.
    const crm = page.getByTestId("pipeline-source-crm");
    await crm.getByTestId("pipeline-source-add").click();
    const connection = crm.getByTestId("pull-connection");
    // Every connection that carries data in is offered, Salesforce and S3.
    await expect(connection.locator("option")).toHaveText([
      "Acme production · Salesforce",
      "Acme EMEA · Salesforce",
      "pipeline-drops · Amazon S3",
    ]);
    await crm.getByTestId("pull-object").fill("Account");
    await crm.getByTestId("cron-preset-hourly").click();
    const connectionId = await connection.inputValue();
    const sent = page.waitForRequest(
      (request) => request.method() === "POST" && request.url().endsWith("/bindings"),
    );
    await crm.getByTestId("pull-create").click();
    expect((await sent).postDataJSON()).toEqual({
      connection_id: connectionId,
      direction: "ingress",
      source: "crm",
      cadence: "0 * * * *",
      read: { object: "Account", mode: "incremental" },
    });
    await expect(crm).toHaveAttribute("data-bound", "true");
    await expect(crm).toContainText("From Acme production · Salesforce");
    await expect(crm.getByTestId("pipeline-source-cadence")).toHaveText("Every hour at :00");

    // billing: CSV files from a bucket folder, read as they arrive (#1606).
    const billing = page.getByTestId("pipeline-source-billing");
    await billing.getByTestId("pipeline-source-add").click();
    await billing
      .getByTestId("pull-connection")
      .selectOption({ label: "pipeline-drops · Amazon S3" });
    await expect(billing.getByTestId("pull-object")).toHaveCount(0);
    await billing.getByTestId("pull-folder").fill("inbound");
    // The form says where the poller will list before anything is saved.
    await expect(billing.getByTestId("pull-reads")).toContainText(
      "s3://acme-tenant-drops/tenants/acme/inbound/billing/*.csv",
    );
    await expect(billing.getByTestId("pull-continuous")).toBeChecked();
    const s3Sent = page.waitForRequest(
      (request) => request.method() === "POST" && request.url().endsWith("/bindings"),
    );
    await billing.getByTestId("pull-create").click();
    expect((await s3Sent).postDataJSON()).toMatchObject({
      direction: "ingress",
      source: "billing",
      cadence: "continuous",
      read: { key_pattern: "inbound/{source}/*.csv" },
    });
    await expect(billing).toContainText("From pipeline-drops · Amazon S3");
    await expect(billing).toContainText(
      "s3://acme-tenant-drops/tenants/acme/inbound/billing/*.csv",
    );
    await expect(billing.getByTestId("pipeline-source-cadence")).toHaveText(
      "As files arrive, checked every minute",
    );

    // Two destinations: signed webhooks scoped to this dataset (#1609).
    for (const host of ["hooks.example.com", "crm-sync.example.com"]) {
      await page.getByTestId("pipeline-add-webhook-open").click();
      await page.getByTestId("pipeline-webhook-url").fill(`https://${host}/er`);
      await page.getByTestId("pipeline-webhook-event-job.succeeded").check();
      const subscribed = page.waitForRequest(
        (request) => request.method() === "POST" && request.url().endsWith("/webhooks"),
      );
      await page.getByTestId("pipeline-webhook-create").click();
      expect((await subscribed).postDataJSON()).toMatchObject({
        url: `https://${host}/er`,
        events: ["job.succeeded"],
        dataset: DS,
      });
      // The secret exists in this one answer, so it is shown now.
      await expect(page.getByTestId("pipeline-webhook-created")).toContainText("shown once");
      await page
        .getByTestId("pipeline-webhook-created")
        .getByRole("button", { name: "Done" })
        .click();
      await expect(page.getByTestId("pipeline-destinations")).toContainText(host);
    }
    await expect(page.getByTestId("page-header")).toContainText(
      "2 sources · 2 pulled · 2 destinations",
    );
    // File destinations are offered now that delivery has shipped (#1607).
    await expect(page.getByTestId("pipeline-add-file-open")).toBeVisible();
    await expect(page.getByTestId("pipeline-delivery-pending")).toHaveCount(0);

    // Change crm's cadence; its schedule follows on the server.
    await crm.getByTestId("pipeline-source-change-cadence").click();
    await crm.getByTestId("cron-preset-weekly").click();
    await crm.getByTestId("cadence-save").click();
    await expect(crm.getByTestId("pipeline-source-cadence")).toHaveText(
      "Every Sunday at 06:00 UTC",
    );

    // Stop pulling into billing: the lane goes back to upload or API push.
    await billing.getByTestId("pipeline-source-remove").click();
    await billing.getByTestId("pipeline-source-remove-confirm").click();
    await expect(billing).toHaveAttribute("data-bound", "false");
    await expect(billing).toContainText("By upload or API push");
  });

  test("an admin adds an S3 destination; its delivery is refused for access, retried, and sent", async ({
    page,
  }, testInfo) => {
    // A mutating journey with two dispatcher turns; the Chromium projects,
    // phone layout included, cover it, as the long flow above does.
    test.skip(testInfo.project.name === "mobile-safari", "long mutating flow; Chromium covers it");
    test.setTimeout(90_000);
    const org = pipelineOrg(testInfo.project.name);
    await login(page, USERS.admin);
    await resetPipeline(page, org);
    await page.goto(`/${org}/${DS}/pipeline`);

    // Golden records and lineage, as JSON Lines, after every run.
    await page.getByTestId("pipeline-add-file-open").click();
    const form = page.getByTestId("pipeline-add-file");
    await expect(form.getByLabel("Deliver to").locator("option")).toHaveText([
      "pipeline-drops · s3://acme-tenant-drops/tenants/acme/",
    ]);
    const connectionId = await form.getByLabel("Deliver to").inputValue();
    await form.getByLabel("Lineage").check();
    await form.getByLabel("Format").selectOption("jsonl");
    const created = page.waitForRequest(
      (request) => request.method() === "POST" && request.url().endsWith("/bindings"),
    );
    await form.getByRole("button", { name: "Add destination" }).click();
    expect((await created).postDataJSON()).toEqual({
      connection_id: connectionId,
      direction: "egress",
      result_kinds: ["golden", "lineage"],
      format: "jsonl",
      trigger: "after_run",
    });
    const destination = page
      .getByTestId("pipeline-destinations")
      .locator('[data-testid^="pipeline-destination-01jm"]');
    await expect(destination).toContainText("Golden records, lineage");
    const delivery = destination.getByTestId("pipeline-destination-delivery");
    await expect(delivery).toContainText(
      "Nothing delivered yet — the next successful run sends the first.",
    );
    await expect(delivery).toHaveAttribute("data-state", "none");

    // Deliver now: the latest succeeded run. It reads as delivering until its
    // job runs — the journal does not move before then.
    const deliver = destination.getByTestId("pipeline-destination-deliver");
    await expect(deliver).toHaveText("Deliver now");
    const queued = page.waitForResponse(
      (response) =>
        response.request().method() === "POST" && response.url().endsWith("/deliveries"),
    );
    await deliver.click();
    const first = await queued;
    expect(first.status()).toBe(202);
    expect(first.request().postDataJSON()).toEqual({});
    const { run_id: runId } = (await first.json()) as { run_id: string };
    await expect(delivery).toHaveAttribute("data-state", "pending");
    await expect(delivery).toContainText("Delivering");
    // Pressing the button moved nothing; only an outcome does.
    await expect(delivery).toHaveAttribute("data-watched", "false");

    // The dispatcher runs it, and the bucket's role refuses this system.
    const refused = await page.request.post(`${MOCK}/__deliver`, {
      data: { org, outcome: "failed", error_class: "access" },
    });
    expect(refused.ok()).toBe(true);
    await expect(delivery).toHaveAttribute("data-state", "failed", { timeout: 15_000 });
    await expect(delivery).toContainText("Golden records, lineage not delivered");
    await expect(destination.getByTestId("pipeline-destination-reason")).toContainText(
      "Access refused",
    );
    // It landed while the reader watched, so it rises in.
    await expect(delivery).toHaveAttribute("data-watched", "true");
    await expect(delivery).toHaveClass(/animate-rise-in/);

    await destination.getByTestId("pipeline-destination-journal-toggle").click();
    const journal = destination.getByTestId("pipeline-destination-journal");
    await expect(
      journal.locator('[data-testid="pipeline-journal-row"][data-state="failed"]'),
    ).toHaveCount(2);
    await expect(journal).toContainText("by hand");
    await expect(journal).toContainText("sts:AssumeRole");

    // Retry: the same run, only what did not go.
    await expect(deliver).toHaveText("Retry");
    const retried = page.waitForResponse(
      (response) =>
        response.request().method() === "POST" && response.url().endsWith("/deliveries"),
    );
    await deliver.click();
    const second = await retried;
    expect(second.status()).toBe(202);
    expect(second.request().postDataJSON()).toEqual({ run_id: runId });
    await expect(delivery).toHaveAttribute("data-state", "pending");

    const sent = await page.request.post(`${MOCK}/__deliver`, {
      data: { org, outcome: "sent" },
    });
    expect(sent.ok()).toBe(true);
    await expect(delivery).toHaveAttribute("data-state", "sent", { timeout: 15_000 });
    await expect(delivery).toContainText("Sent");
    await expect(delivery).toContainText("Golden records, lineage");
    await expect(delivery).toHaveClass(/animate-rise-in/);
    await expect(
      journal.locator('[data-testid="pipeline-journal-row"][data-state="sent"]'),
    ).toHaveCount(2);
    await expect(journal).toContainText("after 2 attempts");
    await expect(journal).toContainText(
      `s3://acme-tenant-drops/tenants/acme/default/${runId}/golden.jsonl`,
    );
    await expect(deliver).toHaveText("Deliver now");

    // Opened afterwards, the same delivery is a still picture.
    await page.reload();
    await expect(delivery).toHaveAttribute("data-state", "sent");
    await expect(delivery).toHaveAttribute("data-watched", "false");
    await expect(delivery).not.toHaveClass(/animate-rise-in/);
  });

  test("a pull that lands while the reader watches rises in; one opened afterwards is still", async ({
    page,
  }, testInfo) => {
    test.skip(testInfo.project.name !== "desktop-chromium", "one watcher is enough");
    // The real 30 s receipts poll is what brings the delivery, so this waits
    // for one; a faked clock stalls the page's own timers instead.
    test.setTimeout(90_000);
    const org = pipelineOrg(testInfo.project.name);
    // A count no earlier attempt landed, so a retry watches a change too.
    const count = 40 + testInfo.retry;
    await login(page, USERS.steward);
    await page.goto(`/${org}/${DS}/pipeline`);

    const landed = page
      .getByTestId("pipeline-source-billing")
      .getByTestId("pipeline-source-landed");
    // At rest on first render, whatever has landed before.
    await expect(landed).not.toHaveText("\u00a0");
    await expect(landed).toHaveAttribute("data-watched", "false");

    const land = await page.request.post(`${MOCK}/__land`, {
      data: { org, source: "billing", new_count: count, changed_count: 2 },
    });
    expect(land.ok()).toBe(true);
    await expect(landed).toContainText(`${String(count)} new, 2 changed`, { timeout: 45_000 });
    await expect(landed).toContainText("Last landed just now");
    await expect(landed).toHaveAttribute("data-watched", "true");
    await expect(landed).toHaveClass(/animate-rise-in/);

    // Opened afterwards, the same delivery is a still picture.
    await page.reload();
    await expect(landed).toContainText(`${String(count)} new, 2 changed`);
    await expect(landed).toHaveAttribute("data-watched", "false");
    await expect(landed).not.toHaveClass(/animate-rise-in/);
  });

  test("pipeline visual baseline @visual", async ({ page }) => {
    await login(page, USERS.admin);
    await page.goto(`/${ORG}/${DS}/pipeline`);
    await expect(page.getByTestId("pipeline-source-crm")).toContainText("300 unchanged");
    await expect(page.getByTestId("pipeline-run-latest")).toContainText("running");
    await expect(page.getByTestId("pipeline-destination-reason")).toContainText("Access refused");
    await expect(page.getByTestId("pipeline-destination-deliver")).toHaveText("Retry");
    await expect(page).toHaveScreenshot("pipeline.png", { fullPage: true });
  });

  test("pipeline delivery journal visual baseline @visual", async ({ page }) => {
    await login(page, USERS.admin);
    await page.goto(`/${ORG}/${DS}/pipeline`);
    const destination = page.getByTestId("pipeline-destination-01jmbind000000000000000002");
    await destination.getByTestId("pipeline-destination-journal-toggle").click();
    await expect(destination.getByTestId("pipeline-journal-run")).toHaveCount(2);
    await expect(destination).toContainText("1,204 rows");
    // Back to the top and off the toggle, so the phone's fixed bars sit where
    // the page baseline above has them and no button is caught mid-hover.
    await page.evaluate(() => {
      window.scrollTo(0, 0);
    });
    await page.mouse.move(0, 0);
    // The whole page, as the baseline above: an element shot of a card this
    // tall is clipped at the viewport, and on a phone it catches the sticky
    // top bar wherever the scroll left it.
    await expect(page).toHaveScreenshot("pipeline-journal.png", { fullPage: true });
  });
});
