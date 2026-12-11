import { readFile } from "node:fs/promises";

import { expect, test } from "@playwright/test";

import { DS, login, USERS } from "./helpers";

/**
 * The Account/Org entity type end-to-end through the UI (design §1.1). The
 * `orgs-dev` fixture org declares `entity_type: account`, so every surface
 * that reads `useOrgEntityType` must switch to the company/domain vocabulary:
 * the duplicates groups preview company + domain (not name + email), and the
 * new-source wizard offers the account canonical attributes (company_name,
 * domain, …) instead of given_name/family_name. Person orgs are the default and
 * are covered — unchanged — by the rest of the suite.
 */
const ACCOUNT_ORG = "orgs-dev";

test.describe("account entity type", () => {
  test("duplicates groups preview company name and domain, not name and email", async ({
    page,
  }) => {
    await login(page, USERS.admin);
    await page.goto(`/${ACCOUNT_ORG}/${DS}/duplicates`);

    const groups = page.getByTestId("duplicate-groups");
    await expect(groups).toBeVisible();
    // The group title is the company name and the secondary line is the domain —
    // the account projection the read API serves off `entity_type: account`.
    await expect(groups).toContainText("Acme Inc.");
    await expect(groups).toContainText("acmeinc.example");
    // A person org would show an email here; an account org must not leak one.
    await expect(groups).not.toContainText("@example.test");
  });

  test("the account pre-merge report exports the company and domain", async ({ page }) => {
    await login(page, USERS.admin);
    await page.goto(`/${ACCOUNT_ORG}/${DS}/duplicates`);
    const [download] = await Promise.all([
      page.waitForEvent("download"),
      page.getByTestId("download-pre-merge").click(),
    ]);
    const csv = await readFile(await download.path(), "utf8");
    expect(csv.split("\n")[0]).toBe(
      "entity_id,master_key,member_count,member_records,golden_company_name,golden_domain,golden_phone_e164",
    );
    expect(csv).toContain(",Acme Inc.,acmeinc.example,");
  });

  test("the new-source wizard maps onto the account canonical attributes", async ({ page }) => {
    await login(page, USERS.admin);

    // The config client defaults to person while it loads. Reproduce that
    // vocabulary even after the read lands, so timing cannot hide a wrong proposal.
    await page.route(`**/api/orgs/${ACCOUNT_ORG}/datasets/${DS}/config`, (route) =>
      route.fulfill({ json: { yaml: "entity_type: person\n" } }),
    );
    const analysisRequests: string[] = [];
    page.on("request", (request) => {
      if (request.url().endsWith("/sources/analysis")) analysisRequests.push(request.url());
    });
    await page.goto(`/${ACCOUNT_ORG}/${DS}/sources/new`);
    await expect(page.getByTestId("new-source-wizard")).toBeVisible();
    const proposal = page.waitForRequest((request) => request.url().endsWith("/sources/mapping"));

    await page.getByTestId("wizard-file").setInputFiles({
      name: "vendor_accounts.csv",
      mimeType: "text/csv",
      buffer: Buffer.from(
        "crm_id,company,website,phone,street,city,state,zip,last_modified\n" +
          "a1,Acme Inc.,https://acme.example,+14155550100,1 Main St,SF,CA,94103,2026-01-01\n" +
          "a2,Globex,https://globex.example,+14155550200,2 Oak Ave,SF,CA,94104,2026-01-02\n",
      ),
    });

    expect((await proposal).postDataJSON()).toEqual({
      columns: [
        "crm_id",
        "company",
        "website",
        "phone",
        "street",
        "city",
        "state",
        "zip",
        "last_modified",
      ],
    });
    // Step 2 (Profile) → Map.
    await expect(page.getByTestId("wizard-profile")).toContainText("2 sample rows, 9 columns");
    await page.getByTestId("wizard-next").click();

    // The Map step offers the ACCOUNT canonical targets, derived live from the
    // org's entity type — company_name/domain exist, the person given_name does
    // not — and the suggestions prefill from the header names.
    await expect(page.getByTestId("wizard-map")).toBeVisible();
    await expect(page.getByTestId("map-given_name")).toHaveCount(0);
    await expect(page.getByTestId("map-family_name")).toHaveCount(0);
    await expect(page.getByTestId("map-company_name")).toHaveValue("company");
    await expect(page.getByTestId("map-domain")).toHaveValue("website");
    await expect(page.getByTestId("map-addr_street")).toHaveValue("street");
    await expect(page.getByTestId("map-addr_postal")).toHaveValue("zip");
    expect(analysisRequests).toEqual([]);
  });

  test("a replacement file can be mapped by hand when suggestions are unavailable", async ({
    page,
  }) => {
    await login(page, USERS.admin);
    await page.goto(`/${ACCOUNT_ORG}/${DS}/sources/new`);
    let releaseFirst!: () => void;
    const resume = new Promise<void>((resolve) => {
      releaseFirst = resolve;
    });
    await page.route("**/sources/mapping", async (route) => {
      const body = route.request().postDataJSON() as { columns: string[] };
      if (body.columns[0] === "old_id") {
        await resume;
        await route.fulfill({
          json: {
            entity_type: "account",
            record_id_column: "old_id",
            updated_at_column: null,
            mappings: [{ attribute: "company_name", column: "old_company" }],
          },
        });
      } else {
        await route.fulfill({ status: 503, json: { detail: "unavailable" } });
      }
    });
    const file = page.getByTestId("wizard-file");
    const first = page.waitForRequest((req) => req.url().endsWith("/sources/mapping"));
    await file.setInputFiles({
      name: "old.csv",
      mimeType: "text/csv",
      buffer: Buffer.from("old_id,old_company\n1,Old\n"),
    });
    const original = await first;
    await file.setInputFiles({
      name: "new.csv",
      mimeType: "text/csv",
      buffer: Buffer.from("new_id,new_company\n2,New\n"),
    });
    await expect(page.getByTestId("wizard-profile")).toContainText("new.csv");
    await expect(page.getByText(/can still map this file by hand/)).toBeVisible();
    releaseFirst();
    await original.response();
    await page.getByTestId("wizard-next").click();
    const company = page.getByTestId("map-company_name");
    await expect(company).toHaveValue("");
    await company.selectOption("new_company");
    await expect(company).toHaveValue("new_company");
  });
});
