import { beforeAll, describe, expect, it } from "vitest";

/**
 * First-run state against a real database (#1404): PGlite running the
 * committed drizzle migrations, as `bff-members.test.ts` does. What is pinned
 * here is the store's own contract; that the two membership-creating paths
 * write a row is pinned beside each of them (`bff-members.test.ts`,
 * `self-serve-signup.test.ts`).
 */

process.env.ERWEB_DATABASE_URL = "pglite://memory";
process.env.ERWEB_SESSION_SECRET = "test-session-secret-test-session-secret";
process.env.ERWEB_CREDENTIAL_KEY = "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=";
process.env.ERSERVER_OPERATOR_TOKEN = "test-operator-token";
delete process.env.ERWEB_TEST_FIXTURES;

const { db, schema } = await import("@/lib/db");
const store = await import("@/lib/bff/onboarding");
const { TOUR_VERSIONS } = await import("@/lib/domain/onboarding");

let seq = 0;
async function makeUser(): Promise<string> {
  seq += 1;
  const id = `onb-user-${String(seq)}`;
  const database = await db();
  await database.insert(schema.users).values({
    id,
    email: `onb${String(seq)}@acme.dev`,
    displayName: `Onboarding ${String(seq)}`,
    passwordHash: null,
  });
  return id;
}

const T1 = new Date("2026-12-06T10:00:00.000Z");
const T2 = new Date("2026-12-06T11:00:00.000Z");

beforeAll(async () => {
  await db();
});

describe("recordOnboarding", () => {
  it("writes one row at the current version, however often it is called", async () => {
    const user = await makeUser();
    const database = await db();
    await store.recordOnboarding(database, { userId: user, org: "acme", kind: "founder" });
    await store.recordOnboarding(database, { userId: user, org: "acme", kind: "founder" });
    const state = await store.readOnboarding(user, "acme");
    expect(state).toEqual({
      kind: "founder",
      version: TOUR_VERSIONS.founder,
      offeredAt: null,
      startedAt: null,
      completedAt: null,
      dismissedAt: null,
      lastStep: null,
    });
  });

  it("keeps each workspace's state apart", async () => {
    const user = await makeUser();
    const database = await db();
    await store.recordOnboarding(database, { userId: user, org: "acme", kind: "founder" });
    await store.recordOnboarding(database, { userId: user, org: "globex", kind: "member" });
    await store.patchOnboarding(user, { org: "acme", kind: "founder", completed: true }, T1);
    expect((await store.readOnboarding(user, "acme"))?.completedAt).toBe(T1.toISOString());
    expect(await store.readOnboarding(user, "globex")).toMatchObject({
      kind: "member",
      completedAt: null,
    });
    expect(await store.readOnboarding(user, "initech")).toBeNull();
  });

  it("goes with the user", async () => {
    const user = await makeUser();
    const database = await db();
    await store.recordOnboarding(database, { userId: user, org: "acme", kind: "member" });
    const { eq } = await import("drizzle-orm");
    await database.delete(schema.users).where(eq(schema.users.id, user));
    expect(await store.readOnboarding(user, "acme")).toBeNull();
  });
});

describe("patchOnboarding", () => {
  it("stamps the server's time, and keeps the first one", async () => {
    const user = await makeUser();
    await store.recordOnboarding(await db(), { userId: user, org: "acme", kind: "member" });
    await store.patchOnboarding(
      user,
      { org: "acme", kind: "member", offered: true, started: true, lastStep: "one" },
      T1,
    );
    const after = await store.patchOnboarding(
      user,
      { org: "acme", kind: "member", offered: true, started: true, lastStep: "two" },
      T2,
    );
    expect(after).toMatchObject({
      offeredAt: T1.toISOString(),
      startedAt: T1.toISOString(),
      lastStep: "two",
    });
  });

  it("records a skip and a finish", async () => {
    const user = await makeUser();
    await store.recordOnboarding(await db(), { userId: user, org: "acme", kind: "member" });
    expect(
      await store.patchOnboarding(user, { org: "acme", kind: "member", dismissed: true }, T1),
    ).toMatchObject({ dismissedAt: T1.toISOString() });
    expect(
      await store.patchOnboarding(user, { org: "acme", kind: "member", completed: true }, T2),
    ).toMatchObject({ completedAt: T2.toISOString(), dismissedAt: T1.toISOString() });
  });

  it("changes nothing, and answers null, where there is no row", async () => {
    const user = await makeUser();
    expect(
      await store.patchOnboarding(user, { org: "acme", kind: "member", started: true }, T1),
    ).toBeNull();
    expect(await store.readOnboarding(user, "acme")).toBeNull();
  });

  it("starts an older version's row over when it is offered again", async () => {
    const user = await makeUser();
    const database = await db();
    await database.insert(schema.userOnboarding).values({
      userId: user,
      org: "acme",
      tourKind: "founder",
      tourVersion: TOUR_VERSIONS.founder - 1,
      offeredAt: T1,
      startedAt: T1,
      completedAt: T1,
      lastStep: "old-step",
    });
    const after = await store.patchOnboarding(
      user,
      { org: "acme", kind: "founder", offered: true },
      T2,
    );
    expect(after).toEqual({
      kind: "founder",
      version: TOUR_VERSIONS.founder,
      offeredAt: T2.toISOString(),
      startedAt: null,
      completedAt: null,
      dismissedAt: null,
      lastStep: null,
    });
  });

  it("returns the row untouched when nothing changes", async () => {
    const user = await makeUser();
    await store.recordOnboarding(await db(), { userId: user, org: "acme", kind: "member" });
    expect(await store.patchOnboarding(user, { org: "acme", kind: "member" }, T1)).toMatchObject({
      offeredAt: null,
    });
  });

  it("reads the founder's row when a user somehow has both in one workspace", async () => {
    const user = await makeUser();
    const database = await db();
    await store.recordOnboarding(database, { userId: user, org: "acme", kind: "member" });
    await store.recordOnboarding(database, { userId: user, org: "acme", kind: "founder" });
    expect((await store.readOnboarding(user, "acme"))?.kind).toBe("founder");
  });
});
