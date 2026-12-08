// @vitest-environment node
import { eq } from "drizzle-orm";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

/**
 * Self-serve signup (#1402) against a real (PGlite) database, with er-server
 * replaced by a scripted operator client. Every refusal is exercised by
 * calling the server functions directly — what an attacker skipping /welcome
 * would do — and asserted on what was (not) written.
 */

process.env.ERWEB_DATABASE_URL = "pglite://memory";
process.env.ERWEB_SESSION_SECRET = "test-session-secret-test-session-secret";
process.env.ERWEB_CREDENTIAL_KEY = "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=";
process.env.ERSERVER_OPERATOR_TOKEN = "test-operator-token";
process.env.ERWEB_SIGNUP_DAILY_CAP = "3";
delete process.env.ERWEB_TEST_FIXTURES;

const upstream = vi.hoisted(() => ({
  orgs: new Set<string>(),
  failNextCreate: false,
  calls: [] as string[],
  /** Every `POST /v1/orgs` body, in order — what er-server was asked for. */
  created: [] as Record<string, unknown>[],
}));

vi.mock("@/lib/bff/admin", async () => {
  const { BffFailure } = await import("@/lib/bff/proxy");
  const { db, schema } = await import("@/lib/db");
  return {
    operatorFetch: (_actor: unknown, path: string, options: { method?: string } = {}) => {
      const method = options.method ?? "GET";
      upstream.calls.push(`${method} ${path}`);
      const org = /^\/v1\/orgs\/([^/]+)/.exec(path)?.[1];
      if (method === "POST" && path === "/v1/orgs") {
        const body = (options as { body?: { name: string } }).body;
        upstream.created.push({ ...body });
        if (upstream.failNextCreate) {
          upstream.failNextCreate = false;
          return Promise.reject(new BffFailure(502, "internal", "provisioning failed"));
        }
        upstream.orgs.add(body?.name ?? "");
        return Promise.resolve({ name: body?.name, state: "provisioning", job_id: "job-1" });
      }
      if (org && !upstream.orgs.has(org)) {
        return Promise.reject(new BffFailure(404, "not_found", "no such org"));
      }
      return Promise.resolve({ name: org, state: "active", active_config_version: 1 });
    },
    mintServiceKeys: async (_actor: unknown, org: string) => {
      const database = await db();
      for (const role of ["viewer", "steward", "admin"] as const) {
        await database
          .insert(schema.orgCredentials)
          .values({
            org,
            role,
            keyId: `k-${org}-${role}`,
            ciphertext: Buffer.from("x"),
            nonce: Buffer.from("n"),
          })
          .onConflictDoNothing();
      }
    },
  };
});

const { db, schema } = await import("@/lib/db");
const { registerFounder } = await import("@/lib/auth/signup");
const { provisionSelfServe } = await import("@/lib/bff/provisioning");
const { createInvite } = await import("@/lib/bff/members");

let seq = 0;
function founder(email?: string) {
  seq += 1;
  return {
    provider: "google",
    sub: `founder-sub-${String(seq)}`,
    email: email ?? `founder${String(seq)}@new.test`,
    hd: null,
    name: `Founder ${String(seq)}`,
    invite: null,
  };
}
const NOON = new Date("2026-12-05T12:00:00Z");

async function membershipsOf(org: string) {
  const database = await db();
  return database.select().from(schema.orgMembers).where(eq(schema.orgMembers.org, org));
}

beforeAll(async () => {
  const database = await db();
  await database.insert(schema.users).values({
    id: "u-dana",
    email: "dana@acme.test",
    passwordHash: "x",
    displayName: "Dana",
  });
  await database.insert(schema.orgsRegistry).values({ org: "taken", displayName: "Taken" });
});

beforeEach(() => {
  upstream.calls.length = 0;
});

describe("registering a founder", () => {
  it("creates the user, the Google identity and the registry row together", async () => {
    const who = founder();
    const { org, userId } = await registerFounder(
      who,
      { displayName: "Acme Corp", entityType: "account" },
      NOON,
    );
    expect(org).toBe("acme-corp");
    const database = await db();
    const [user] = await database.select().from(schema.users).where(eq(schema.users.id, userId));
    expect(user?.passwordHash).toBeNull();
    expect(user?.termsAcceptedAt?.toISOString()).toBe(NOON.toISOString());
    const [row] = await database
      .select()
      .from(schema.orgsRegistry)
      .where(eq(schema.orgsRegistry.org, org));
    expect(row).toMatchObject({
      foundedBySubject: who.sub,
      foundedEntityType: "account",
      provisionState: "provisioning",
      provisionedByUser: userId,
    });
  });

  it("refuses a second workspace for the same Google account", async () => {
    const who = founder();
    await registerFounder(who, { displayName: "First One", entityType: "person" }, NOON);
    await expect(
      registerFounder(who, { displayName: "Second One", entityType: "person" }, NOON),
    ).rejects.toMatchObject({ status: 409 });
  });

  it("two concurrent submits by one Google account found one workspace, and the other gets a 409", async () => {
    const who = founder();
    const day = new Date("2026-12-12T10:00:00Z");
    const results = await Promise.allSettled([
      registerFounder(who, { displayName: "Race Alpha", entityType: "person" }, day),
      registerFounder(who, { displayName: "Race Beta", entityType: "person" }, day),
    ]);
    expect(results.map((r) => r.status).sort()).toEqual(["fulfilled", "rejected"]);
    const refused = results.find((r) => r.status === "rejected");
    expect(refused?.status === "rejected" ? refused.reason : null).toMatchObject({ status: 409 });
    const database = await db();
    const rows = await database
      .select()
      .from(schema.orgsRegistry)
      .where(eq(schema.orgsRegistry.foundedBySubject, who.sub));
    expect(rows).toHaveLength(1);
  });

  it("sends anyone a pending invite is waiting for to /join, and creates nothing", async () => {
    const who = founder("invited@new.test");
    await createInvite("taken", "invited@new.test", "viewer", "dana@acme.test");
    await expect(
      registerFounder(who, { displayName: "Sneaky Fork", entityType: "person" }, NOON),
    ).rejects.toMatchObject({ status: 409, body: { detail: { redirect: "/join" } } });
    const database = await db();
    expect(
      await database.select().from(schema.users).where(eq(schema.users.email, "invited@new.test")),
    ).toEqual([]);
    expect(
      await database
        .select()
        .from(schema.orgsRegistry)
        .where(eq(schema.orgsRegistry.org, "sneaky-fork")),
    ).toEqual([]);
  });

  it("refuses the staff domain", async () => {
    const who = { ...founder("ops@dupezero.com"), hd: "dupezero.com" };
    await expect(
      registerFounder(who, { displayName: "Staff Corp", entityType: "person" }, NOON),
    ).rejects.toMatchObject({ status: 403 });
  });

  it("refuses an email that already has an account", async () => {
    await expect(
      registerFounder(
        founder("dana@acme.test"),
        { displayName: "Dana Inc", entityType: "person" },
        NOON,
      ),
    ).rejects.toMatchObject({ status: 409 });
  });

  it("refuses a reserved slug, with a usable suggestion", async () => {
    await expect(
      registerFounder(founder(), { displayName: "Login", entityType: "person" }, NOON),
    ).rejects.toMatchObject({ status: 422, body: { detail: { suggestion: "login-2" } } });
  });

  it("refuses a taken slug, suggesting -2", async () => {
    await expect(
      registerFounder(founder(), { displayName: "Taken", entityType: "person" }, NOON),
    ).rejects.toMatchObject({ status: 409, body: { detail: { suggestion: "taken-2" } } });
    const { org } = await registerFounder(
      founder(),
      { displayName: "Taken", entityType: "person", slug: "taken-2" },
      NOON,
    );
    expect(org).toBe("taken-2");
  });
});

describe("the daily cap", () => {
  it("refuses past the cap and resets the next UTC day", async () => {
    const day = new Date("2026-12-07T09:00:00Z");
    for (const name of ["Cap One", "Cap Two", "Cap Three"]) {
      await registerFounder(founder(), { displayName: name, entityType: "person" }, day);
    }
    await expect(
      registerFounder(
        founder(),
        { displayName: "Cap Four", entityType: "person" },
        new Date("2026-12-07T23:59:00Z"),
      ),
    ).rejects.toMatchObject({ status: 429 });
    const { org } = await registerFounder(
      founder(),
      { displayName: "Cap Four", entityType: "person" },
      new Date("2026-12-08T00:01:00Z"),
    );
    expect(org).toBe("cap-four");
  });
});

/** Each first-run row in `org`, as [user, kind] (#1404). */
async function firstRunOf(org: string): Promise<[string, string][]> {
  const database = await db();
  const rows = await database
    .select()
    .from(schema.userOnboarding)
    .where(eq(schema.userOnboarding.org, org));
  return rows.map((row) => [row.userId, row.tourKind]);
}

describe("provisioning a self-serve workspace", () => {
  it("creates the org, seals keys, adds the admin, puts it on the free plan — in that order", async () => {
    const { org, userId } = await registerFounder(
      founder(),
      { displayName: "Order Matters", entityType: "person" },
      new Date("2026-12-10T10:00:00Z"),
    );
    upstream.calls.length = 0; // only provisioning's own calls
    await provisionSelfServe({ user: { email: "f@new.test" } }, { org, founderId: userId });
    expect(upstream.calls).toEqual([
      `GET /v1/orgs/${org}`,
      "POST /v1/orgs",
      `PATCH /v1/orgs/${org}/allowance`,
    ]);
    expect((await membershipsOf(org)).map((m) => [m.userId, m.role])).toEqual([[userId, "admin"]]);
    const database = await db();
    // The founder is first-time here: their landing offers the founder tour (#1404).
    expect(await firstRunOf(org)).toEqual([[userId, "founder"]]);
    const [row] = await database
      .select()
      .from(schema.orgsRegistry)
      .where(eq(schema.orgsRegistry.org, org));
    expect(row?.provisionState).toBe("ready");
  });

  it("leaves no membership when the org was never created, and Try again finishes it", async () => {
    const { org, userId } = await registerFounder(
      founder(),
      { displayName: "Flaky Start", entityType: "person" },
      new Date("2026-12-11T10:00:00Z"),
    );
    upstream.failNextCreate = true;
    await expect(
      provisionSelfServe({ user: { email: "f@new.test" } }, { org, founderId: userId }),
    ).rejects.toBeDefined();
    expect(await membershipsOf(org)).toEqual([]);
    expect(await firstRunOf(org)).toEqual([]);
    const database = await db();
    const [failed] = await database
      .select()
      .from(schema.orgsRegistry)
      .where(eq(schema.orgsRegistry.org, org));
    expect(failed?.provisionState).toBe("failed");

    await provisionSelfServe({ user: { email: "f@new.test" } }, { org, founderId: userId });
    expect((await membershipsOf(org)).map((m) => m.role)).toEqual(["admin"]);
    // Written with the membership, and once, however many attempts it took.
    expect(await firstRunOf(org)).toEqual([[userId, "founder"]]);
    const [ready] = await database
      .select()
      .from(schema.orgsRegistry)
      .where(eq(schema.orgsRegistry.org, org));
    expect(ready?.provisionState).toBe("ready");
  });
});

describe("the founder's entity type", () => {
  it("asks er-server for an accounts workspace when the founder chose accounts (#1721)", async () => {
    const { org, userId } = await registerFounder(
      founder(),
      { displayName: "Account Co", entityType: "account" },
      new Date("2026-12-12T10:00:00Z"),
    );
    upstream.created.length = 0;
    await provisionSelfServe({ user: { email: "f@new.test" } }, { org, founderId: userId });
    expect(upstream.created).toEqual([{ name: org, entity_type: "account" }]);
  });

  it("carries the same choice through Try again", async () => {
    const { org, userId } = await registerFounder(
      founder(),
      { displayName: "Retry Accounts", entityType: "account" },
      new Date("2026-12-13T10:00:00Z"),
    );
    upstream.created.length = 0;
    upstream.failNextCreate = true;
    await expect(
      provisionSelfServe({ user: { email: "f@new.test" } }, { org, founderId: userId }),
    ).rejects.toBeDefined();
    await provisionSelfServe({ user: { email: "f@new.test" } }, { org, founderId: userId });
    // The refused attempt and the retry asked for the same thing.
    expect(upstream.created).toEqual([
      { name: org, entity_type: "account" },
      { name: org, entity_type: "account" },
    ]);
  });

  it("asks for people when the founder chose people", async () => {
    const { org, userId } = await registerFounder(
      founder(),
      { displayName: "People Co", entityType: "person" },
      new Date("2026-12-14T10:00:00Z"),
    );
    upstream.created.length = 0;
    await provisionSelfServe({ user: { email: "f@new.test" } }, { org, founderId: userId });
    expect(upstream.created).toEqual([{ name: org, entity_type: "person" }]);
  });
});
