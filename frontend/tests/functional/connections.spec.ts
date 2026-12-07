import { expect, test, type Page } from "@playwright/test";

import { connectionsOrg, login, ORG, USERS } from "./helpers";

/**
 * The Connections page (#1608). Before it, a connection existed only through
 * the public API (#1604): the Schedules screen's pull picker told an admin to
 * POST one by hand, and nothing anywhere said whether a connection's last
 * test had passed.
 */

/** A connection's row, found by its label — never by row order. */
function row(page: Page, label: string) {
  return page
    .locator('[data-testid^="connection-01"]')
    .filter({ has: page.getByTestId("connection-label").getByText(label, { exact: true }) });
}

test.describe("connections", () => {
  test("a viewer reads every connection's directions and health, with no controls", async ({
    page,
  }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/settings/connections`);

    const salesforce = row(page, "Acme production");
    await expect(salesforce).toContainText("Salesforce");
    await expect(salesforce.getByTestId("connection-directions")).toHaveText("InOut");
    await expect(salesforce.getByTestId("connection-target")).toContainText(
      "acme.my.salesforce.com",
    );
    await expect(salesforce.getByTestId("connection-health")).toContainText("Test passed");

    // A failed test says what it found, in the server's words.
    const s3 = row(page, "Acme drop bucket");
    await expect(s3).toContainText("Amazon S3");
    await expect(s3.getByTestId("connection-target")).toContainText(
      "s3://acme-tenant-drops/tenants/acme/",
    );
    await expect(s3.getByTestId("connection-health")).toContainText("Test failed");
    await expect(s3.getByTestId("connection-health")).toContainText("AccessDenied");
    // The external ID is shown: the customer's trust policy has to name it.
    await expect(s3.getByTestId("connection-external-id")).not.toBeEmpty();
    // ...and so is that trust policy (#1662): this deployment's account,
    // narrowed to its own roles, with this connection's external ID.
    const externalId = (await s3.getByTestId("connection-external-id").textContent()) ?? "";
    await s3.getByTestId("connection-trust").getByText("Trust policy for this role").click();
    const policy = s3.getByTestId("trust-policy-document");
    await expect(policy).toContainText('"AWS": "arn:aws:iam::123456789012:root"');
    await expect(policy).toContainText(
      '"aws:PrincipalArn": "arn:aws:iam::123456789012:role/er-dev-*"',
    );
    await expect(policy).toContainText(`"sts:ExternalId": "${externalId}"`);

    // The operator's bucket, converged into a connection (#1606), says whose
    // access reads it instead of showing a role it does not have.
    const operator = row(page, "S3 ingest (operator)");
    await expect(operator.getByTestId("connection-directions")).toHaveText("In");
    await expect(operator.getByTestId("connection-host-identity")).toContainText(
      "this system's own access",
    );
    await expect(operator.getByTestId("connection-external-id")).toHaveCount(0);
    await expect(operator.getByTestId("connection-trust")).toHaveCount(0);

    await expect(page.getByTestId("connection-test")).toHaveCount(0);
    await expect(page.getByTestId("connection-delete")).toHaveCount(0);
    await expect(page.getByTestId("connection-new")).toHaveCount(0);
    await expect(page.getByTestId("connections-admin-only")).toBeVisible();
  });

  test("an admin adds an S3 connection, is handed its external ID, and tests it", async ({
    page,
  }, testInfo) => {
    // A form journey of a dozen steps. Linux WebKit spends 3-6 s on each
    // stable-element wait here, so the journey outlasts even 90 s on a loaded
    // runner; it runs on the two Chromium projects, phone layout included,
    // as the house's other long mutating flows run once off WebKit.
    test.skip(testInfo.project.name === "mobile-safari", "long mutating flow; Chromium covers it");
    test.setTimeout(90_000);
    const org = connectionsOrg(testInfo.project.name);
    const name = `new-drops-${String(testInfo.retry)}`;
    await login(page, USERS.admin);
    await page.goto(`/${org}/settings/connections`);

    // A long workspace name must fit alongside the header controls. Page
    // overflow shifts the phone's visual viewport when an input gets focus.
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
      await page.evaluate(() => document.documentElement.clientWidth),
    );
    const form = page.getByTestId("connection-new");
    await expect(page.getByTestId("connection-provider-s3")).toBeChecked();
    await page.getByTestId("connection-name").fill(name);
    await page.getByTestId("connection-display-name").fill(`New drops ${String(testInfo.retry)}`);
    await page.getByTestId("connection-direction-egress").uncheck();

    // What is missing is named before anything is sent...
    await page.getByTestId("connection-create").click();
    await expect(form.getByRole("alert")).toHaveText("The bucket is required.");

    // ...and a shape only er-server judges is refused in its own words.
    await page.getByTestId("connection-bucket").fill("acme-new-drops");
    await page.getByTestId("connection-prefix").fill("in");
    await page.getByTestId("connection-region").fill("eu-west-1");
    await page.getByTestId("connection-role-arn").fill("not-a-role");
    await page.getByTestId("connection-create").click();
    await expect(form.getByRole("alert")).toContainText("is not an IAM role ARN");

    await page.getByTestId("connection-role-arn").fill("arn:aws:iam::123456789012:role/er-in");
    const sent = page.waitForRequest(
      (request) => request.method() === "POST" && request.url().endsWith("/connections"),
    );
    await page.getByTestId("connection-create").click();
    expect((await sent).postDataJSON()).toEqual({
      provider: "s3",
      name,
      display_name: `New drops ${String(testInfo.retry)}`,
      directions: ["ingress"],
      settings: {
        bucket: "acme-new-drops",
        prefix: "in",
        region: "eu-west-1",
        role_arn: "arn:aws:iam::123456789012:role/er-in",
      },
    });

    const created = page.getByTestId("connection-created");
    await expect(created).toContainText("trust policy");
    const external = row(page, `New drops ${String(testInfo.retry)}`);
    await expect(external.getByTestId("connection-directions")).toHaveText("In");
    const id = await external.getByTestId("connection-external-id").textContent();
    expect(id).toMatch(/^er-/);
    await expect(created).toContainText(id ?? "");
    // The trust policy the role needs comes with it, naming that same ID.
    await expect(created.getByTestId("trust-policy-document")).toContainText(
      `"sts:ExternalId": "${id ?? ""}"`,
    );

    // Nothing tested yet, so nothing claims to be healthy.
    await expect(external.getByTestId("connection-health")).toContainText("Not tested");
    await external.getByTestId("connection-test").click();
    // The mock, like a real role whose trust policy does not name us yet,
    // refuses the listing; the row says so with the reason.
    await expect(external.getByTestId("connection-health")).toContainText("Test failed");
    await expect(external.getByTestId("connection-health")).toContainText("AccessDenied");
  });

  test("an admin adds a Salesforce connection, whose secret is never shown back", async ({
    page,
  }, testInfo) => {
    // A form journey of a dozen steps: WebKit's stable-element waits alone
    // take most of the default 30 s on a loaded runner.
    test.setTimeout(90_000);
    const org = connectionsOrg(testInfo.project.name);
    const name = `acme-uat-${String(testInfo.retry)}`;
    await login(page, USERS.admin);
    await page.goto(`/${org}/settings/connections`);

    await page.getByTestId("connection-provider-salesforce").check();
    await expect(page.getByTestId("connection-s3-fields")).toHaveCount(0);
    await page.getByTestId("connection-name").fill(name);
    await page.getByTestId("connection-instance-url").fill("https://acme--uat.my.salesforce.com");
    await page.getByTestId("connection-client-id").fill("3MVG9-consumer-key");
    await page.getByTestId("connection-client-secret").fill("s3cr3t-never-echoed");
    await expect(page.getByTestId("connection-client-secret")).toHaveAttribute("type", "password");
    await page.getByTestId("connection-create").click();

    const added = row(page, name);
    await expect(added).toContainText("acme--uat.my.salesforce.com");
    await expect(page.getByTestId("connection-created")).toContainText("is saved");
    await expect(page.getByTestId("connections-page")).not.toContainText("s3cr3t-never-echoed");

    await added.getByTestId("connection-test").click();
    await expect(added.getByTestId("connection-health")).toContainText("Test passed");
  });

  test("deleting a connection a pipeline uses is refused with the reason; an unused one goes", async ({
    page,
  }, testInfo) => {
    // A form journey of a dozen steps: WebKit's stable-element waits alone
    // take most of the default 30 s on a loaded runner.
    test.setTimeout(90_000);
    const org = connectionsOrg(testInfo.project.name);
    await login(page, USERS.admin);
    // Its own unused connection, so a retry has one to delete too.
    const label = `Spare ${String(testInfo.retry)}`;
    const made = await page.request.post(`/api/orgs/${org}/connections`, {
      data: {
        provider: "s3",
        name: `spare-${String(testInfo.retry)}`,
        display_name: label,
        directions: ["egress"],
        settings: {
          bucket: "spare",
          region: "us-east-1",
          role_arn: "arn:aws:iam::123456789012:role/spare",
        },
      },
    });
    expect(made.status()).toBe(201);
    await page.goto(`/${org}/settings/connections`);

    const used = row(page, "Acme production");
    await used.getByTestId("connection-delete").click();
    await used.getByTestId("connection-delete-confirm").click();
    await expect(used.getByRole("alert")).toContainText("is in use by source binding");
    await expect(used.getByRole("alert")).toContainText("remove those first");

    const spare = row(page, label);
    await spare.getByTestId("connection-delete").click();
    await spare.getByTestId("connection-delete-confirm").click();
    await expect(spare).toHaveCount(0);
    await expect(used).toHaveCount(1);
  });

  test("connections visual baseline @visual", async ({ page }) => {
    await login(page, USERS.admin);
    await page.goto(`/${ORG}/settings/connections`);
    await expect(row(page, "Acme drop bucket").getByTestId("connection-health")).toContainText(
      "AccessDenied",
    );
    // The short fixture names both fit, including on the phone projects.
    for (const control of ["org-switcher", "dataset-switcher"]) {
      const label = page.getByTestId(control).locator("span.truncate");
      expect(await label.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
    }
    await expect(page).toHaveScreenshot("connections.png", { fullPage: true });
  });
});
