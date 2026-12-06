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

    // The file destination is listed and honest that nothing delivers to it yet.
    const destination = page.getByTestId("pipeline-destination-01jmbind000000000000000002");
    await expect(destination).toContainText("Acme drop bucket");
    await expect(destination).toContainText("Golden records, duplicate groups");
    await expect(destination).toContainText("After every run");
    await expect(destination).toContainText("Not delivering yet");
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
      "pipeline-add-webhook-open",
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
    // The file destination is not offered: delivery has not shipped (#1607).
    await expect(page.getByTestId("pipeline-add-file-open")).toHaveCount(0);
    await expect(page.getByTestId("pipeline-delivery-pending")).toContainText(
      "not switched on yet",
    );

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
    await expect(page).toHaveScreenshot("pipeline.png", { fullPage: true });
  });
});
