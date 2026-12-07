// @vitest-environment node
import { eq } from "drizzle-orm";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";

/**
 * The first-sign-in router and Join (#1400), against a real (PGlite) database.
 *
 * The router's order is the specification (epic #1396): the first match wins,
 * so each case below is built so that it is the FIRST rule to match, and the
 * cases that guard the product's two costly mistakes — a member offered
 * /welcome (a duplicate tenant) and an account matched by email (a takeover) —
 * are asserted on what was written, not only on where the browser went.
 */

process.env.ERWEB_DATABASE_URL = "pglite://memory";
process.env.ERWEB_SESSION_SECRET = "test-session-secret-test-session-secret";
process.env.ERWEB_CREDENTIAL_KEY = "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=";
process.env.ERSERVER_OPERATOR_TOKEN = "test-operator-token";
process.env.ERWEB_SELF_SERVE_SIGNUP_ENABLED = "1";
delete process.env.ERWEB_TEST_FIXTURES;

const { db, schema } = await import("@/lib/db");
const { firstSignIn } = await import("@/lib/auth/first-signin");
const { isStaffAccount } = await import("@/lib/auth/staff");
const { joinInvites, joinableInvites } = await import("@/lib/auth/join");
const { readPendingIdentity } = await import("@/lib/auth/pending-identity");
const { createInvite } = await import("@/lib/bff/members");

const pending = {
  state: "s",
  nonce: "n",
  verifier: "v".repeat(43),
  next: null,
  invite: null as string | null,
  intent: "login" as const,
  linkUserId: null,
};
let seq = 0;
function claims(email: string, hd: string | null = null) {
  seq += 1;
  return {
    sub: `sub-${String(seq)}`,
    email,
    hd,
    name: `Person ${String(seq)}`,
    emailVerified: true,
  };
}

async function expire(inviteId: string) {
  const database = await db();
  await database
    .update(schema.invites)
    .set({ expiresAt: new Date(Date.now() - 1000) })
    .where(eq(schema.invites.id, inviteId));
}

async function usersWith(email: string) {
  const database = await db();
  return database.select().from(schema.users).where(eq(schema.users.email, email));
}

beforeAll(async () => {
  const database = await db();
  await database.insert(schema.users).values([
    { id: "u-dana", email: "dana@acme.test", passwordHash: "x", displayName: "Dana" },
    { id: "u-pw", email: "a@x.com", passwordHash: "x", displayName: "Has a password" },
  ]);
  await database.insert(schema.orgsRegistry).values([
    { org: "acme", displayName: "Acme" },
    { org: "globex", displayName: "Globex" },
  ]);
});

beforeEach(() => {
  process.env.ERWEB_SELF_SERVE_SIGNUP_ENABLED = "1";
});

describe("the first-sign-in router, in order", () => {
  it("makes the staff domain a super admin on a session, holding no pending identity", async () => {
    // The whole rule is tests/unit/staff-rule.test.ts; this pins its place in
    // the order — before any invite, and before founding.
    const invite = await createInvite("acme", "ops@dupezero.com", "viewer", "dana@acme.test");
    const result = await firstSignIn(claims("ops@dupezero.com", "dupezero.com"), {
      ...pending,
      invite: invite.token,
    });
    expect(result).toMatchObject({ path: "staff", target: "/admin" });
    expect(result.sessionToken).toBeTruthy();
    expect(result.pendingIdentity).toBeUndefined();
    expect(await usersWith("ops@dupezero.com")).toMatchObject([
      { isSuperAdmin: true, superAdminSource: "google_domain", passwordHash: null },
    ]);
  });

  it("sends an invite link for this email to /join for that invite", async () => {
    const invite = await createInvite("acme", "link@new.test", "steward", "dana@acme.test");
    const result = await firstSignIn(claims("link@new.test"), { ...pending, invite: invite.token });
    expect(result).toMatchObject({ path: "invite_link", target: "/join" });
    expect(readPendingIdentity(result.pendingIdentity)?.invite).toBe(invite.token);
  });

  it("refuses an invite link sent to another email", async () => {
    const invite = await createInvite("acme", "intended@new.test", "viewer", "dana@acme.test");
    const result = await firstSignIn(claims("someone-else@new.test"), {
      ...pending,
      invite: invite.token,
    });
    expect(result).toMatchObject({
      path: "invite_other_email",
      target: "/login?error=sso_invite_email",
    });
    expect(result.pendingIdentity).toBeUndefined();
  });

  it("recognises a member by a pending invite for the verified email, with no link", async () => {
    await createInvite("acme", "nolink@new.test", "steward", "dana@acme.test");
    const result = await firstSignIn(claims("nolink@new.test"), pending);
    expect(result).toMatchObject({ path: "invite_email", target: "/join" });
  });

  it("matches the address exactly — no Gmail dot or plus folding", async () => {
    await createInvite("acme", "first.last@gmail.test", "viewer", "dana@acme.test");
    const folded = await firstSignIn(claims("firstlast@gmail.test"), pending);
    const plussed = await firstSignIn(claims("first.last+x@gmail.test"), pending);
    expect(folded.path).toBe("founder");
    expect(plussed.path).toBe("founder");
  });

  it("shows only-expired invites as expired rather than founding", async () => {
    const invite = await createInvite("acme", "late@new.test", "viewer", "dana@acme.test");
    await expire(invite.invite_id);
    const result = await firstSignIn(claims("late@new.test"), pending);
    expect(result).toMatchObject({ path: "invite_expired", target: "/join" });
  });

  it("never signs into, or links to, an account that already has the email", async () => {
    const result = await firstSignIn(claims("a@x.com"), pending);
    expect(result).toMatchObject({
      path: "password_conflict",
      target: "/login?error=sso_password_account",
    });
    expect(result.pendingIdentity).toBeUndefined();
    const database = await db();
    expect(
      await database.select().from(schema.identities).where(eq(schema.identities.userId, "u-pw")),
    ).toEqual([]);
  });

  it("sends a founder to /welcome when signup is on", async () => {
    const result = await firstSignIn(claims("founder@new.test"), pending);
    expect(result).toMatchObject({ path: "founder", target: "/welcome" });
    expect(readPendingIdentity(result.pendingIdentity)?.email).toBe("founder@new.test");
  });

  it("tells a founder to ask their admin when signup is off", async () => {
    process.env.ERWEB_SELF_SERVE_SIGNUP_ENABLED = "";
    const { firstSignIn: fresh } = await freshRouter();
    const result = await fresh(claims("founder2@new.test"), pending);
    expect(result).toMatchObject({ path: "no_access", target: "/login?error=sso_no_access" });
  });

  it("creates no user at all — the row waits for Join or /welcome", async () => {
    await firstSignIn(claims("abandons@new.test"), pending);
    expect(await usersWith("abandons@new.test")).toEqual([]);
  });
});

async function freshRouter() {
  const { vi } = await import("vitest");
  vi.resetModules();
  return import("@/lib/auth/first-signin");
}

describe("isStaffAccount", () => {
  it.each([
    ["hd and the email domain both the staff domain", "a@dupezero.com", "dupezero.com", true],
    ["the email domain alone", "a@dupezero.com", null, false],
    ["hd alone", "a@gmail.com", "dupezero.com", false],
    ["a look-alike domain", "a@dupezone.com", "dupezone.com", false],
  ])("%s", (_label, email, hd, expected) => {
    expect(isStaffAccount({ email, hd, emailVerified: true }, "dupezero.com")).toBe(expected);
  });
});

describe("Join", () => {
  it("lists every live invite for the email, with the org's name and the inviter's", async () => {
    await createInvite("acme", "two@new.test", "steward", "dana@acme.test");
    await createInvite("globex", "two@new.test", "admin", "nobody@globex.test");
    const { live } = await joinableInvites({ email: "two@new.test", invite: null });
    expect(live.map((i) => [i.org_name, i.role, i.invited_by])).toEqual([
      ["Acme", "steward", "Dana"],
      ["Globex", "admin", "nobody@globex.test"],
    ]);
  });

  it("joins both, creating one password-less user with the Google identity", async () => {
    const who = { sub: "sub-two", email: "two@new.test", hd: null, name: "Two", invite: null };
    const { live } = await joinableInvites(who);
    const joined = await joinInvites(
      who,
      live.map((i) => i.invite_id),
    );
    expect(joined.orgs).toEqual(["acme", "globex"]);
    const [user] = await usersWith("two@new.test");
    expect(user?.passwordHash).toBeNull();
    const database = await db();
    const memberships = await database
      .select()
      .from(schema.orgMembers)
      .where(eq(schema.orgMembers.userId, user?.id ?? ""));
    expect(memberships.map((m) => [m.org, m.role]).sort()).toEqual([
      ["acme", "steward"],
      ["globex", "admin"],
    ]);
    const ids = await database
      .select()
      .from(schema.identities)
      .where(eq(schema.identities.userId, user?.id ?? ""));
    expect(ids.map((i) => [i.provider, i.subject])).toEqual([["google", "sub-two"]]);
  });

  it("twice is one membership: the second submit is refused", async () => {
    const invite = await createInvite("acme", "twice@new.test", "viewer", "dana@acme.test");
    const who = { sub: "sub-twice", email: "twice@new.test", hd: null, name: null, invite: null };
    const [first, second] = await Promise.allSettled([
      joinInvites(who, [invite.invite_id]),
      joinInvites(who, [invite.invite_id]),
    ]);
    expect([first.status, second.status].sort()).toEqual(["fulfilled", "rejected"]);
    const [user] = await usersWith("twice@new.test");
    const database = await db();
    const memberships = await database
      .select()
      .from(schema.orgMembers)
      .where(eq(schema.orgMembers.userId, user?.id ?? ""));
    expect(memberships).toHaveLength(1);
  });

  it("refuses an invite sent to another email, whatever its id", async () => {
    const invite = await createInvite("acme", "victim@new.test", "admin", "dana@acme.test");
    const attacker = {
      sub: "sub-att",
      email: "attacker@new.test",
      hd: null,
      name: null,
      invite: null,
    };
    await expect(joinInvites(attacker, [invite.invite_id])).rejects.toMatchObject({ status: 409 });
    expect(await usersWith("attacker@new.test")).toEqual([]);
  });

  it("refuses an expired invite", async () => {
    const invite = await createInvite("acme", "expired@new.test", "viewer", "dana@acme.test");
    await expire(invite.invite_id);
    const who = { sub: "sub-exp", email: "expired@new.test", hd: null, name: null, invite: null };
    await expect(joinInvites(who, [invite.invite_id])).rejects.toMatchObject({ status: 409 });
  });

  it("refuses to attach to an existing account with the same email (never auto-link)", async () => {
    const invite = await createInvite("globex", "a@x.com", "viewer", "dana@acme.test");
    const who = { sub: "sub-takeover", email: "a@x.com", hd: null, name: null, invite: null };
    await expect(joinInvites(who, [invite.invite_id])).rejects.toMatchObject({ status: 409 });
    const database = await db();
    expect(
      await database.select().from(schema.orgMembers).where(eq(schema.orgMembers.userId, "u-pw")),
    ).toEqual([]);
  });
});
