// @vitest-environment node
import { and, eq } from "drizzle-orm";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

/**
 * The staff rule (#1401) as a SECURITY INVARIANT, against a real (PGlite)
 * database. Super admin is the most powerful role in the product, and this is
 * the only path that grants it without a human doing so — so every case here
 * asserts what was WRITTEN (the user row, the session row, the audit trail),
 * not only where the browser was sent.
 *
 * The rule: a Google sign-in is staff only when the ID token's `hd` claim is
 * the staff domain AND the email's domain is the staff domain AND the email is
 * verified. Never the address alone. A `google_domain` grant is re-checked on
 * every sign-in and revoked when it no longer holds; a `manual` grant is never
 * touched; and the session a domain grant rides on dies 12 hours after it was
 * created, however active it was, because Google does not tell us when someone
 * leaves.
 */

process.env.ERWEB_DATABASE_URL = "pglite://memory";
process.env.ERWEB_SESSION_SECRET = "test-session-secret-test-session-secret";
process.env.ERWEB_CREDENTIAL_KEY = "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=";
process.env.ERSERVER_OPERATOR_TOKEN = "test-operator-token";
process.env.ERWEB_SELF_SERVE_SIGNUP_ENABLED = "1";
delete process.env.ERWEB_STAFF_GOOGLE_DOMAIN; // the default: dupezero.com
delete process.env.ERWEB_TEST_FIXTURES;

const { db, schema } = await import("@/lib/db");
const { isStaffAccount, STAFF_SESSION_MS } = await import("@/lib/auth/staff");
const { firstSignIn } = await import("@/lib/auth/first-signin");
const { signInWithProvider } = await import("@/lib/auth/sso-signin");
const { createSession, identityFromToken } = await import("@/lib/auth/session");

const HOUR = 60 * 60 * 1000;
const ORIGIN = "https://dupezero.com";
const pending = {
  state: "s",
  nonce: "n",
  verifier: "v".repeat(43),
  next: null as string | null,
  invite: null as string | null,
  intent: "login" as const,
  linkUserId: null,
};

let seq = 0;
function google(email: string, hd: string | null, sub?: string) {
  seq += 1;
  return {
    provider: "google",
    subject: sub ?? `sub-staff-${String(seq)}`,
    email,
    hd,
    name: `Person ${String(seq)}`,
    emailVerified: true,
  };
}

async function userBySub(sub: string) {
  const database = await db();
  const rows = await database
    .select({ user: schema.users })
    .from(schema.identities)
    .innerJoin(schema.users, eq(schema.identities.userId, schema.users.id))
    .where(and(eq(schema.identities.provider, "google"), eq(schema.identities.subject, sub)))
    .limit(1);
  return rows[0]?.user;
}

async function userRow(id: string) {
  const database = await db();
  const rows = await database.select().from(schema.users).where(eq(schema.users.id, id));
  return rows[0];
}

async function auditOf(userId: string, action: string) {
  const database = await db();
  return database
    .select()
    .from(schema.audit)
    .where(and(eq(schema.audit.userId, userId), eq(schema.audit.action, action)));
}

async function sessionsOf(userId: string) {
  const database = await db();
  return database.select().from(schema.sessions).where(eq(schema.sessions.userId, userId));
}

/** A returning sign-in: the identity exists, so the router must never be reached. */
function returning(claims: ReturnType<typeof google>) {
  return signInWithProvider(claims, pending, ORIGIN, () =>
    Promise.reject(new Error("a known identity must not reach the router")),
  );
}

beforeAll(async () => {
  const database = await db();
  await database.insert(schema.users).values([
    // The operator's account: a password and a MANUAL grant, which the domain
    // rule must never change — whatever the Google account it links says.
    {
      id: "u-manual",
      email: "admin@dupezone.com",
      passwordHash: "x",
      displayName: "Operator",
      isSuperAdmin: true,
      superAdminSource: "manual",
    },
    // A super admin from before #1398's backfill: NULL reads as manual.
    {
      id: "u-legacy",
      email: "legacy@dupezone.com",
      passwordHash: "x",
      displayName: "Legacy",
      isSuperAdmin: true,
    },
    // A password account that links a dupezero.com Google account.
    { id: "u-password", email: "pw@dupezero.com", passwordHash: "x", displayName: "Password" },
    // A domain grant, for the session-lifetime cases.
    {
      id: "u-domain",
      email: "domain@dupezero.com",
      passwordHash: null,
      displayName: "Domain",
      isSuperAdmin: true,
      superAdminSource: "google_domain",
    },
    { id: "u-member", email: "member@acme.test", passwordHash: "x", displayName: "Member" },
  ]);
  await database.insert(schema.identities).values([
    {
      id: "i-manual",
      userId: "u-manual",
      provider: "google",
      subject: "sub-manual",
      emailAtLink: "admin@dupezone.com",
    },
    {
      id: "i-legacy",
      userId: "u-legacy",
      provider: "google",
      subject: "sub-legacy",
      emailAtLink: "legacy@dupezone.com",
    },
    {
      id: "i-password",
      userId: "u-password",
      provider: "google",
      subject: "sub-password",
      emailAtLink: "pw@dupezero.com",
    },
  ]);
  await database.insert(schema.orgsRegistry).values({ org: "acme", displayName: "Acme" });
});

afterEach(() => {
  vi.useRealTimers();
});

describe("the staff test", () => {
  it.each([
    ["hd, the email's domain and verification all hold", "ops@dupezero.com", "dupezero.com", true],
    ["a Gmail account, which has no hd", "ops@gmail.com", null, false],
    ["hd is another Workspace", "ops@other.com", "other.com", false],
    ["an @dupezero.com address with no hd", "ops@dupezero.com", null, false],
    ["hd=dupezero.com with an address on another domain", "ops@gmail.com", "dupezero.com", false],
    ["an address on a subdomain", "ops@eu.dupezero.com", "dupezero.com", false],
    ["hd on a subdomain", "ops@dupezero.com", "eu.dupezero.com", false],
    ["the look-alike dupezone.com", "admin@dupezone.com", "dupezone.com", false],
    ["the domain as the local part", "dupezero.com@gmail.com", "dupezero.com", false],
    ["no local part", "@dupezero.com", "dupezero.com", false],
    ["no @ at all", "dupezero.com", "dupezero.com", false],
  ])("%s", (_label, email, hd, expected) => {
    expect(isStaffAccount(google(email, hd), "dupezero.com")).toBe(expected);
  });

  it("is never staff when the email is unverified, even with hd and the domain", () => {
    const unverified = { ...google("ops@dupezero.com", "dupezero.com"), emailVerified: false };
    expect(isStaffAccount(unverified, "dupezero.com")).toBe(false);
  });
});

describe("a first sign-in that passes the staff test", () => {
  it("creates a password-less super admin granted by google_domain, landing on /admin", async () => {
    const claims = google("first@dupezero.com", "dupezero.com");
    const result = await firstSignIn(claims, pending);
    expect(result).toMatchObject({ path: "staff", target: "/admin" });
    expect(result.sessionToken).toBeTruthy();
    expect(result.pendingIdentity).toBeUndefined();

    const user = await userBySub(claims.subject);
    expect(user).toMatchObject({
      email: "first@dupezero.com",
      passwordHash: null,
      isSuperAdmin: true,
      superAdminSource: "google_domain",
    });
    const identity = await identityFromToken(result.sessionToken ?? "");
    expect(identity?.user).toMatchObject({ isSuperAdmin: true, superAdminSource: "google_domain" });

    const [session] = await sessionsOf(user?.id ?? "");
    expect(session?.absoluteExpiry).toBe(true);
    expect(session?.expiresAt.getTime()).toBeLessThanOrEqual(Date.now() + STAFF_SESSION_MS);
    expect(STAFF_SESSION_MS).toBe(12 * HOUR);

    const granted = await auditOf(user?.id ?? "", "user.super_admin.granted");
    expect(granted.map((row) => row.detail)).toEqual([{ reason: "google_domain" }]);
  });

  it("never attaches to an existing account with the same email", async () => {
    // pw@dupezero.com has a password. A NEW Google account (another sub) saying
    // it is that address must not be signed into it, nor promote it.
    const result = await firstSignIn(google("pw@dupezero.com", "dupezero.com"), pending);
    expect(result).toMatchObject({ target: "/login?error=sso_password_account" });
    expect(result.sessionToken).toBeUndefined();
    expect(await userRow("u-password")).toMatchObject({
      isSuperAdmin: false,
      superAdminSource: null,
    });
    expect(await auditOf("u-password", "user.super_admin.granted")).toEqual([]);
  });

  it.each([
    ["a Gmail account", "ops@gmail.com", null],
    ["hd=other.com", "ops@other.com", "other.com"],
    ["an @dupezero.com email with no hd", "nohd@dupezero.com", null],
    ["hd=dupezero.com with an email on another domain", "ops2@gmail.com", "dupezero.com"],
  ])("%s takes the normal router path and is granted nothing", async (_label, email, hd) => {
    const claims = google(email, hd);
    const result = await firstSignIn(claims, pending);
    expect(result).toMatchObject({ path: "founder", target: "/welcome" });
    expect(result.sessionToken).toBeUndefined();
    expect(await userBySub(claims.subject)).toBeUndefined();
  });
});

describe("every sign-in after the first re-runs the test", () => {
  it("revokes a google_domain grant that no longer holds, ending every staff session", async () => {
    const sub = "sub-leaver";
    const first = await firstSignIn(google("leaver@dupezero.com", "dupezero.com", sub), pending);
    const userId = (await userBySub(sub))?.id ?? "";
    expect(await identityFromToken(first.sessionToken ?? "")).not.toBeNull();

    const result = await returning(google("leaver@dupezero.com", null, sub));
    expect(await userRow(userId)).toMatchObject({ isSuperAdmin: false, superAdminSource: null });
    // No membership: the "no workspace" notice, as for anyone else.
    expect(result.target).toBe("/login?error=no-workspace");
    // The staff-era session is gone, not merely demoted.
    expect(await identityFromToken(first.sessionToken ?? "")).toBeNull();
    const now = await identityFromToken(result.sessionToken ?? "");
    expect(now?.user.isSuperAdmin).toBe(false);
    const [session] = await sessionsOf(userId);
    expect(session?.absoluteExpiry).toBe(false);

    const revoked = await auditOf(userId, "user.super_admin.revoked");
    expect(revoked.map((row) => row.detail)).toEqual([{ reason: "google_domain" }]);
  });

  it("treats a sign-in through another provider as not passing: the grant is revoked (#1843)", async () => {
    // A staff member who linked a second provider and signs in with it: that
    // provider cannot assert the Workspace, so the grant cannot ride it.
    const sub = "sub-other-provider";
    const first = await firstSignIn(google("twoway@dupezero.com", "dupezero.com", sub), pending);
    const userId = (await userBySub(sub))?.id ?? "";
    const database = await db();
    await database.insert(schema.identities).values({
      id: "i-twoway-acme",
      userId,
      provider: "acme",
      subject: "acme-twoway",
      emailAtLink: "twoway@dupezero.com",
    });

    const result = await returning({
      ...google("twoway@dupezero.com", "dupezero.com", "acme-twoway"),
      provider: "acme",
    });
    expect(result.target).not.toBe("/admin");
    expect(result.sessionMaxAgeSeconds).toBeUndefined();
    expect(await userRow(userId)).toMatchObject({ isSuperAdmin: false, superAdminSource: null });
    expect(await identityFromToken(first.sessionToken ?? "")).toBeNull();
    expect((await identityFromToken(result.sessionToken ?? ""))?.user.isSuperAdmin).toBe(false);
  });

  it("grants again when a password-less account passes again", async () => {
    const sub = "sub-returner";
    await firstSignIn(google("returner@dupezero.com", "dupezero.com", sub), pending);
    await returning(google("returner@dupezero.com", null, sub));
    const userId = (await userBySub(sub))?.id ?? "";
    const result = await returning(google("returner@dupezero.com", "dupezero.com", sub));
    expect(result.target).toBe("/admin");
    expect(await userRow(userId)).toMatchObject({
      isSuperAdmin: true,
      superAdminSource: "google_domain",
    });
    expect(await auditOf(userId, "user.super_admin.granted")).toHaveLength(2);
  });

  it("keeps a passing google_domain grant on a fresh 12-hour session, auditing nothing new", async () => {
    const sub = "sub-stayer";
    await firstSignIn(google("stayer@dupezero.com", "dupezero.com", sub), pending);
    const userId = (await userBySub(sub))?.id ?? "";
    const result = await returning(google("stayer@dupezero.com", "dupezero.com", sub));
    expect(result.target).toBe("/admin");
    const sessions = await sessionsOf(userId);
    expect(sessions.map((row) => row.absoluteExpiry)).toEqual([true, true]);
    expect(await auditOf(userId, "user.super_admin.granted")).toHaveLength(1);
    expect(await auditOf(userId, "user.super_admin.revoked")).toEqual([]);
  });

  it.each([
    ["a manual grant", "u-manual", "sub-manual", "admin@dupezone.com"],
    ["a NULL source, which reads as manual", "u-legacy", "sub-legacy", "legacy@dupezone.com"],
  ])("never demotes %s", async (_label, userId, sub, email) => {
    const before = await userRow(userId);
    await returning(google(email, null, sub));
    await returning(google(email, "other.com", sub));
    expect(await userRow(userId)).toMatchObject({
      isSuperAdmin: true,
      superAdminSource: before?.superAdminSource ?? null,
    });
    expect(await auditOf(userId, "user.super_admin.revoked")).toEqual([]);
  });

  it("never promotes a password account, whatever Google account it linked", async () => {
    const result = await returning(google("pw@dupezero.com", "dupezero.com", "sub-password"));
    expect(await userRow("u-password")).toMatchObject({
      isSuperAdmin: false,
      superAdminSource: null,
    });
    expect(result.target).not.toBe("/admin");
    expect(await auditOf("u-password", "user.super_admin.granted")).toEqual([]);
  });
});

describe("a staff session's lifetime", () => {
  it("is refused 12 hours after creation, even with activity in between", async () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    const start = Date.now();
    vi.setSystemTime(start);
    const token = await createSession("u-domain", { absoluteMs: STAFF_SESSION_MS });
    // Activity every 90 minutes — each one past the hourly slide threshold.
    for (let at = 1.5 * HOUR; at < 12 * HOUR; at += 1.5 * HOUR) {
      vi.setSystemTime(start + at);
      expect((await identityFromToken(token))?.user.isSuperAdmin).toBe(true);
    }
    vi.setSystemTime(start + 12 * HOUR + 1000);
    expect(await identityFromToken(token)).toBeNull();
  });

  it("control: the same activity keeps an ordinary session alive, and sliding", async () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    const start = Date.now();
    vi.setSystemTime(start);
    const token = await createSession("u-member");
    for (let at = 1.5 * HOUR; at < 12 * HOUR; at += 1.5 * HOUR) {
      vi.setSystemTime(start + at);
      expect(await identityFromToken(token)).not.toBeNull();
    }
    vi.setSystemTime(start + 12 * HOUR + 1000);
    expect(await identityFromToken(token)).not.toBeNull();
  });

  it("a google_domain grant is not super admin on a session that could outlive 12 hours", async () => {
    // Defence in depth: no path creates one today, and if one ever does the
    // power must not ride it.
    const token = await createSession("u-domain");
    const identity = await identityFromToken(token);
    expect(identity?.user.isSuperAdmin).toBe(false);
  });

  it("a manual grant keeps its ordinary sliding session", async () => {
    const token = await createSession("u-manual");
    expect((await identityFromToken(token))?.user.isSuperAdmin).toBe(true);
  });
});
