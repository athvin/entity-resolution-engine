import { expect, test, type APIResponse, type Page } from "@playwright/test";

import { chooseGoogleAccount, snap } from "./helpers";

/**
 * #1619's first acceptance box, on the real stack: "A founder who signs up can
 * create a dataset and deliver 200 records. The 201st is refused with the plan
 * message, and reads keep working."
 *
 * Every step is the real one:
 *
 * - Google sign-in through the mock IdP (#1399), served beside the app.
 * - The first-sign-in router to /welcome (#1400).
 * - `POST /api/auth/signup/workspace` (#1402, #1720), which commits the founder,
 *   the free plan and its provisioning job in one Rust transaction.
 * - Provisioning on the real er-server and dispatcher, through the kind
 *   cluster's `ER_PROVISION_*` profile (values-kind-fullstack.yaml), with
 *   every job a real Kubernetes Job (#1761).
 * - A dataset the founder creates.
 * - Deliveries through the BFF's import route.
 * - The engine's real run.
 * - The server's 402.
 *
 * Nothing is seeded for this founder, and every name is new per run, because
 * the tier's database outlives a run.
 *
 * This is the local proof. The deployed one belongs to #1408's four-path smoke
 * test, on an environment #1722 has given a provisioning profile.
 */

const ACTIVE = ["queued", "dispatching", "running", "retrying", "canceling"];

/** A `crm` delivery in the account starter's shape (fixtures/static/acct_10). */
function crmCsv(from: number, to: number): Buffer {
  const rows = ["crm_id,company,website,phone,street,city,state,zip,last_modified"];
  for (let i = from; i <= to; i += 1) {
    const n = String(i).padStart(4, "0");
    rows.push(
      `C${n},Founder Customer ${n} Ltd,customer${n}.example.com,+1415555${n},` +
        `${String(i)} Market St,San Francisco,CA,94103,2026-01-01`,
    );
  }
  return Buffer.from(`${rows.join("\n")}\n`);
}

async function deliver(page: Page, org: string, ds: string, csv: Buffer): Promise<APIResponse> {
  return page.request.post(`/api/orgs/${org}/datasets/${ds}/imports?source=crm`, {
    multipart: { file: { name: "crm.csv", mimeType: "text/csv", buffer: csv } },
  });
}

async function waitForQuietQueue(page: Page, org: string, ds: string): Promise<void> {
  await expect(async () => {
    const response = await page.request.get(`/api/orgs/${org}/datasets/${ds}/jobs?limit=20`);
    expect(response.ok()).toBe(true);
    const jobs = (await response.json()) as { state: string }[];
    expect(jobs.length).toBeGreaterThan(0);
    expect(jobs.filter((job) => ACTIVE.includes(job.state))).toEqual([]);
  }).toPass({ timeout: 420_000, intervals: [3_000] });
}

test("a founder on the free plan delivers 200 records, the 201st is refused, and reads keep working", async ({
  browser,
  page,
  isMobile,
}) => {
  test.skip(isMobile, "the founder journey runs once");
  test.setTimeout(900_000);
  const stamp = Date.now().toString(36);
  const email = `founder-${stamp}@founders.test`;
  const account = { sub: `sub-${email}`, email, name: "Free Founder" };

  // --- sign in with Google, and found a workspace --------------------------
  await chooseGoogleAccount(page.context(), account);
  await page.goto("/api/auth/sso/google/start");
  await expect(page).toHaveURL(/\/welcome$/);
  // The front door's beats (#1403): who you are, the workspace's name, what it
  // deduplicates and the terms, then provisioning, then "ready" with a button
  // into the workspace. The same sequence the functional tier drives
  // (front-door.spec.ts, a11y.spec.ts).
  await page.getByTestId("welcome-continue").click();
  await page.getByTestId("welcome-name").fill(`Free ${stamp}`);
  await page.getByTestId("welcome-name-next").click();
  await page.getByTestId("welcome-type-account").check();
  await page.getByTestId("welcome-terms").check();
  await snap(page, "founder-welcome");
  const registration = page.waitForResponse("**/api/auth/signup/workspace");
  await page.getByTestId("welcome-submit").click();
  const org = `free-${stamp}`;
  expect((await registration).status()).toBe(201);
  await expect(page).toHaveURL(new RegExp(`/welcome\\?org=${org}$`));
  await page.reload();
  // Real provisioning: the `provision` job runs on the dispatcher and as
  // Kubernetes Jobs; "ready" is the org reading `active`.
  await expect(page.getByTestId("welcome-ready")).toBeVisible({ timeout: 180_000 });
  await page.getByTestId("welcome-open").click();
  await expect(page).toHaveURL(new RegExp(`/${org}(/|$)`), { timeout: 60_000 });
  await snap(page, "founder-landed");

  const plan = await page.request.get(`/api/orgs/${org}/record-usage`);
  expect(plan.ok()).toBe(true);
  expect(await plan.json()).toMatchObject({ plan: "free", allowance: 200, limit: 200 });

  // --- create a dataset ------------------------------------------------------
  const created = await page.request.post(`/api/orgs/${org}/datasets`, {
    data: { name: "crm", entity_type: "account" },
  });
  expect(created.status(), await created.text()).toBe(202);
  await expect(async () => {
    const response = await page.request.get(`/api/orgs/${org}/datasets`);
    expect(response.ok()).toBe(true);
    const datasets = (await response.json()) as { name: string; state?: string }[];
    expect(datasets).toContainEqual(expect.objectContaining({ name: "crm", state: "active" }));
  }).toPass({ timeout: 180_000, intervals: [2_000] });

  // --- 200 records: accepted, and the engine runs them ----------------------
  const accepted = await deliver(page, org, "crm", crmCsv(1, 200));
  expect(accepted.status(), await accepted.text()).toBe(202);
  await waitForQuietQueue(page, org, "crm");
  const jobs = (await (
    await page.request.get(`/api/orgs/${org}/datasets/crm/jobs?limit=20`)
  ).json()) as { state: string; kind: string }[];
  expect(
    jobs.filter((job) => job.state !== "succeeded"),
    JSON.stringify(jobs),
  ).toEqual([]);
  await expect(async () => {
    const usage = await page.request.get(`/api/orgs/${org}/record-usage`);
    expect(await usage.json()).toMatchObject({ plan: "free", records: 200, allowance: 200 });
  }).toPass({ timeout: 60_000, intervals: [2_000] });

  // --- the 201st: refused with the plan message, and nothing is queued ------
  const refused = await deliver(page, org, "crm", crmCsv(201, 201));
  const body = (await refused.json()) as { code?: string; message?: string };
  expect(refused.status(), JSON.stringify(body)).toBe(402);
  expect(body.code).toBe("allowance_reached");
  expect(body.message ?? "").toMatch(/^Free plan — 200 records: /);
  expect(body.message).toContain("Reads, reviews and exports continue");
  const after = (await (
    await page.request.get(`/api/orgs/${org}/datasets/crm/jobs?limit=20`)
  ).json()) as unknown[];
  expect(after).toHaveLength(jobs.length);

  // --- reads keep working ------------------------------------------------------
  const golden = await page.request.get(`/api/orgs/${org}/datasets/crm/golden-records`);
  expect(golden.ok(), await golden.text()).toBe(true);
  const datasets = await page.request.get(`/api/orgs/${org}/datasets`);
  expect(datasets.ok()).toBe(true);
  const usage = await page.request.get(`/api/orgs/${org}/record-usage`);
  expect(await usage.json()).toMatchObject({ plan: "free", records: 200, allowance: 200 });
  const usageLoaded = page.waitForResponse(`**/api/orgs/${org}/record-usage`, { timeout: 60_000 });
  await page.goto(`/${org}/settings/usage`);
  const usageResponse = await usageLoaded;
  expect(usageResponse.ok(), await usageResponse.text()).toBe(true);
  await expect(page.getByTestId("record-usage-plan")).toHaveText("Free plan — 200 records", {
    timeout: 15_000,
  });
  await expect(page.getByTestId("record-usage-total")).toContainText("200");
  await snap(page, "founder-usage-at-limit");

  const fresh = await browser.newContext({ baseURL: new URL(page.url()).origin });
  try {
    await chooseGoogleAccount(fresh, account);
    const reopened = await fresh.newPage();
    await reopened.goto("/api/auth/sso/google/start");
    await expect(reopened).toHaveURL(new RegExp(`/${org}(/|$)`), { timeout: 60_000 });
    const signedInUsage = await reopened.request.get(`/api/orgs/${org}/record-usage`);
    expect(signedInUsage.ok(), await signedInUsage.text()).toBe(true);
    expect(await signedInUsage.json()).toMatchObject({
      plan: "free",
      records: 200,
      allowance: 200,
    });
  } finally {
    await fresh.close();
  }
});
