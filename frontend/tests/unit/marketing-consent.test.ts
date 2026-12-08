// @vitest-environment node
import { and, eq } from "drizzle-orm";
import { beforeAll, describe, expect, it, vi } from "vitest";

/**
 * Product-update consent (#1847) against a real (PGlite) database: off unless
 * the person ticks the box at /welcome or /join, opt-in and withdrawal through
 * the same Settings choice, and an audit row for every change — and none for a
 * request that changes nothing.
 */

process.env.ERWEB_DATABASE_URL = "pglite://memory";
process.env.ERWEB_SESSION_SECRET = "test-session-secret-test-session-secret";
process.env.ERWEB_CREDENTIAL_KEY = "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=";
process.env.ERSERVER_OPERATOR_TOKEN = "test-operator-token";
delete process.env.ERWEB_TEST_FIXTURES;

// registerFounder asks er-server whether a slug is taken; every slug is free.
vi.mock("@/lib/bff/admin", async () => {
  const { BffFailure } = await import("@/lib/bff/proxy");
  return {
    operatorFetch: () => Promise.reject(new BffFailure(404, "not_found", "no such org")),
    mintServiceKeys: () => Promise.resolve(),
  };
});

const { db, schema } = await import("@/lib/db");
const { registerFounder } = await import("@/lib/auth/signup");
const { joinInvites } = await import("@/lib/auth/join");
const { createInvite } = await import("@/lib/bff/members");
const { MARKETING_OPT_IN, MARKETING_OPT_OUT, readMarketingChoice, setMarketingChoice } =
  await import("@/lib/auth/marketing-consent");

const NOON = new Date("2026-12-08T12:00:00Z");
let seq = 0;

function person(label: string) {
  seq += 1;
  return {
    provider: "google",
    sub: `consent-sub-${String(seq)}`,
    email: `${label}${String(seq)}@consent.test`,
    hd: null,
    name: `Person ${String(seq)}`,
    invite: null,
  };
}

async function optInAt(userId: string): Promise<Date | null> {
  const database = await db();
  const [row] = await database
    .select({ at: schema.users.marketingOptInAt })
    .from(schema.users)
    .where(eq(schema.users.id, userId));
  return row?.at ?? null;
}

async function consentAudit(userId: string) {
  const database = await db();
  const rows = await database
    .select({ action: schema.audit.action, detail: schema.audit.detail, at: schema.audit.at })
    .from(schema.audit)
    .where(eq(schema.audit.userId, userId));
  return rows
    .filter((row) => row.action === MARKETING_OPT_IN || row.action === MARKETING_OPT_OUT)
    .sort((a, b) => a.at.getTime() - b.at.getTime())
    .map(({ action, detail }) => ({ action, detail }));
}

beforeAll(async () => {
  const database = await db();
  await database
    .insert(schema.orgsRegistry)
    .values({ org: "consent-co", displayName: "Consent Co" })
    .onConflictDoNothing();
});

describe("at /welcome", () => {
  it("is off by default: the terms alone opt nobody in, and nothing is audited", async () => {
    const { userId } = await registerFounder(
      person("quiet"),
      { displayName: "Quiet Founder", entityType: "person" },
      NOON,
    );
    expect(await optInAt(userId)).toBeNull();
    expect(await consentAudit(userId)).toEqual([]);
  });

  it("records the founder's opt-in with the account, and audits it", async () => {
    const { userId } = await registerFounder(
      person("keen"),
      { displayName: "Keen Founder", entityType: "account", marketingOptIn: true },
      NOON,
    );
    expect((await optInAt(userId))?.toISOString()).toBe(NOON.toISOString());
    expect(await consentAudit(userId)).toEqual([
      { action: MARKETING_OPT_IN, detail: { source: "welcome" } },
    ]);
  });
});

describe("at /join", () => {
  it("is off by default", async () => {
    const who = person("member");
    const invite = await createInvite("consent-co", who.email, "viewer", "dana@consent.test");
    const { userId } = await joinInvites(who, [invite.invite_id]);
    expect(await optInAt(userId)).toBeNull();
    expect(await consentAudit(userId)).toEqual([]);
  });

  it("records a member's opt-in, and audits it", async () => {
    const who = person("keenmember");
    const invite = await createInvite("consent-co", who.email, "steward", "dana@consent.test");
    const { userId } = await joinInvites(who, [invite.invite_id], { marketingOptIn: true });
    expect(await optInAt(userId)).not.toBeNull();
    expect(await consentAudit(userId)).toEqual([
      { action: MARKETING_OPT_IN, detail: { source: "join" } },
    ]);
  });
});

describe("in Settings → Profile", () => {
  it("opts in, withdraws and opts in again through the same choice, auditing each change", async () => {
    const { userId } = await registerFounder(
      person("settings"),
      { displayName: "Settings Founder", entityType: "person" },
      NOON,
    );
    const actor = { userId, actingRole: "user", sessionId: "s-1" };

    const optedIn = await setMarketingChoice(actor, true, "settings", NOON);
    expect(optedIn).toEqual({ optedIn: true, since: NOON });

    const withdrawn = await setMarketingChoice(actor, false, "settings");
    expect(withdrawn).toEqual({ optedIn: false, since: null });
    expect(await readMarketingChoice(userId)).toEqual({ optedIn: false, since: null });

    await setMarketingChoice(actor, true, "settings");
    expect((await readMarketingChoice(userId)).optedIn).toBe(true);

    expect(await consentAudit(userId)).toEqual([
      { action: MARKETING_OPT_IN, detail: { source: "settings" } },
      { action: MARKETING_OPT_OUT, detail: { source: "settings" } },
      { action: MARKETING_OPT_IN, detail: { source: "settings" } },
    ]);
  });

  it("writes nothing for a choice that is already in place", async () => {
    const { userId } = await registerFounder(
      person("steady"),
      { displayName: "Steady Founder", entityType: "person", marketingOptIn: true },
      NOON,
    );
    const actor = { userId, actingRole: "user", sessionId: "s-2" };
    // Already in: a second yes neither moves the time nor adds a row.
    await setMarketingChoice(actor, true, "settings", new Date("2026-12-09T00:00:00Z"));
    expect((await optInAt(userId))?.toISOString()).toBe(NOON.toISOString());
    await setMarketingChoice(actor, false, "settings");
    await setMarketingChoice(actor, false, "settings");
    expect(await consentAudit(userId)).toEqual([
      { action: MARKETING_OPT_IN, detail: { source: "welcome" } },
      { action: MARKETING_OPT_OUT, detail: { source: "settings" } },
    ]);
  });

  it("carries the session on the Settings audit row", async () => {
    const { userId } = await registerFounder(
      person("session"),
      { displayName: "Session Founder", entityType: "person" },
      NOON,
    );
    await setMarketingChoice({ userId, actingRole: "user", sessionId: "s-3" }, true, "settings");
    const database = await db();
    const [row] = await database
      .select({ sessionId: schema.audit.sessionId, role: schema.audit.actingRole })
      .from(schema.audit)
      .where(and(eq(schema.audit.userId, userId), eq(schema.audit.action, MARKETING_OPT_IN)));
    expect(row).toEqual({ sessionId: "s-3", role: "user" });
  });
});
