// @vitest-environment node
import { eq } from "drizzle-orm";
import { beforeAll, describe, expect, it, vi } from "vitest";

/**
 * What a VERIFIED provider account means to the product (#1399, #1843),
 * against a real (PGlite) database. The protocol checks are oidc-sso.ts's and
 * the mock-IdP Playwright spec's; these are the decisions after them — above
 * all, that an unknown account is never matched to a user by email, and that
 * an identity is the `(provider, subject)` pair, never the subject alone.
 */

process.env.ERWEB_DATABASE_URL = "pglite://memory";
process.env.ERWEB_SESSION_SECRET = "test-session-secret-test-session-secret";
process.env.ERWEB_CREDENTIAL_KEY = "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=";
process.env.ERSERVER_OPERATOR_TOKEN = "test-operator-token";
delete process.env.ERWEB_TEST_FIXTURES;

const { db, schema } = await import("@/lib/db");
const signin = await import("@/lib/auth/sso-signin");
const identities = await import("@/lib/db/pglite-identities");
const { firstSignIn } = await import("@/lib/auth/first-signin");

const ORIGIN = "https://dupezero.com";
const pending = {
  state: "s",
  nonce: "n",
  verifier: "v".repeat(43),
  next: null as string | null,
  invite: null,
  intent: "login" as const,
  linkUserId: null as string | null,
};
const claims = (sub: string, email: string) => ({
  provider: "google",
  subject: sub,
  email,
  hd: null,
  name: null,
  emailVerified: true,
});
const neverRouted = () => Promise.reject(new Error("the router must not be reached"));

function identityOf(userId: string) {
  return {
    sessionId: `session-${userId}`,
    user: { id: userId, email: `${userId}@acme.test`, displayName: userId, isSuperAdmin: false },
    memberships: [],
    impersonating: null,
  };
}

async function sessionsOf(userId: string) {
  const database = await db();
  return database.select().from(schema.sessions).where(eq(schema.sessions.userId, userId));
}

beforeAll(async () => {
  const database = await db();
  await database.insert(schema.users).values([
    { id: "u-linked", email: "linked@acme.test", passwordHash: "x", displayName: "Linked" },
    { id: "u-password", email: "a@x.com", passwordHash: "x", displayName: "Password only" },
    {
      id: "u-disabled",
      email: "off@acme.test",
      passwordHash: "x",
      displayName: "Off",
      disabledAt: new Date(),
    },
    { id: "u-google-only", email: "g@acme.test", passwordHash: null, displayName: "Google only" },
  ]);
  await database
    .insert(schema.orgMembers)
    .values({ userId: "u-linked", org: "acme", role: "steward" });
  await database.insert(schema.identities).values([
    {
      id: "i-linked",
      userId: "u-linked",
      provider: "google",
      subject: "sub-linked",
      emailAtLink: "linked@acme.test",
    },
    {
      id: "i-disabled",
      userId: "u-disabled",
      provider: "google",
      subject: "sub-disabled",
      emailAtLink: "off@acme.test",
    },
    {
      id: "i-google-only",
      userId: "u-google-only",
      provider: "google",
      subject: "sub-g",
      emailAtLink: "g@acme.test",
    },
  ]);
});

describe("signing in with Google", () => {
  it("signs a linked user in and lands them where password login would", async () => {
    const result = await signin.signInWithProvider(
      claims("sub-linked", "linked@acme.test"),
      pending,
      ORIGIN,
      neverRouted,
    );
    expect(result.target).toBe("/acme");
    expect(result.sessionToken).toBeTruthy();
    const database = await db();
    const [row] = await database
      .select({ lastLoginAt: schema.identities.lastLoginAt })
      .from(schema.identities)
      .where(eq(schema.identities.id, "i-linked"));
    expect(row?.lastLoginAt).toBeInstanceOf(Date);
    const audit = await database
      .select()
      .from(schema.audit)
      .where(eq(schema.audit.userId, "u-linked"));
    expect(
      audit.some(
        (a) => a.action === "auth.login" && (a.detail as { method?: string }).method === "google",
      ),
    ).toBe(true);
  });

  it("honours a same-origin next, and only a same-origin next", async () => {
    const inside = await signin.signInWithProvider(
      claims("sub-linked", "x"),
      { ...pending, next: "/acme/default/records" },
      ORIGIN,
      neverRouted,
    );
    expect(inside.target).toBe("/acme/default/records");
    const outside = await signin.signInWithProvider(
      claims("sub-linked", "x"),
      { ...pending, next: "https://evil.example/" },
      ORIGIN,
      neverRouted,
    );
    expect(outside.target).toBe("/acme");
  });

  it("refuses a disabled account with sso_disabled and no session", async () => {
    const before = (await sessionsOf("u-disabled")).length;
    const result = await signin.signInWithProvider(
      claims("sub-disabled", "off@acme.test"),
      pending,
      ORIGIN,
      neverRouted,
    );
    expect(result).toEqual({ target: "/login?error=sso_disabled" });
    expect((await sessionsOf("u-disabled")).length).toBe(before);
  });

  it("never signs a password account in because a Google account claims its email", async () => {
    // a@x.com has a password and no identity. A Google account saying it is
    // a@x.com goes to the REAL first-sign-in router, which refuses it, and no
    // session for that user is created.
    const result = await signin.signInWithProvider(
      claims("sub-stranger", "a@x.com"),
      pending,
      ORIGIN,
      firstSignIn,
    );
    expect(result).toMatchObject({ target: "/login?error=sso_password_account" });
    expect(result.sessionToken).toBeUndefined();
    expect(result.pendingIdentity).toBeUndefined();
    expect(await sessionsOf("u-password")).toEqual([]);
  });

  it("keys on the provider too: another provider's identical subject is not this user", async () => {
    // `sub-linked` is u-linked's GOOGLE subject. The same string from another
    // provider is a different account, so it goes to the router, not into
    // u-linked's session.
    let routed: { provider: string; subject: string } | null = null;
    const result = await signin.signInWithProvider(
      { ...claims("sub-linked", "linked@acme.test"), provider: "acme" },
      pending,
      ORIGIN,
      (routedClaims) => {
        routed = { provider: routedClaims.provider, subject: routedClaims.subject };
        return Promise.resolve({ target: "/routed" });
      },
    );
    expect(result).toEqual({ target: "/routed" });
    expect(routed).toEqual({ provider: "acme", subject: "sub-linked" });
  });
});

describe("another provider, through the same decisions", () => {
  it("links under the provider's own id and answers ?<provider>=linked", async () => {
    const result = await signin.linkProvider(
      { ...claims("acme-sub-1", "a@x.com"), provider: "acme" },
      { ...pending, intent: "link", next: "/acme/settings/profile", linkUserId: "u-password" },
      identityOf("u-password"),
      ORIGIN,
    );
    expect(result).toEqual({ target: "/acme/settings/profile?acme=linked" });
    const database = await db();
    const rows = await database
      .select()
      .from(schema.identities)
      .where(eq(schema.identities.subject, "acme-sub-1"));
    expect(rows.map((row) => [row.provider, row.userId])).toEqual([["acme", "u-password"]]);
  });

  it("signs the linked user back in, audited as that provider", async () => {
    const result = await signin.signInWithProvider(
      { ...claims("acme-sub-1", "a@x.com"), provider: "acme" },
      pending,
      ORIGIN,
      neverRouted,
    );
    expect(result.sessionToken).toBeTruthy();
    const database = await db();
    const audit = await database
      .select()
      .from(schema.audit)
      .where(eq(schema.audit.userId, "u-password"));
    expect(
      audit.some(
        (a) => a.action === "auth.login" && (a.detail as { method?: string }).method === "acme",
      ),
    ).toBe(true);
  });
});

describe("linking a Google account", () => {
  const link = { ...pending, intent: "link" as const, next: "/acme/settings/profile" };

  it("attaches the account to the signed-in user and returns to Settings", async () => {
    const result = await signin.linkProvider(
      claims("sub-new", "a+google@x.com"),
      { ...link, linkUserId: "u-password" },
      identityOf("u-password"),
      ORIGIN,
    );
    expect(result).toEqual({ target: "/acme/settings/profile?google=linked" });
    const database = await db();
    const rows = await database
      .select()
      .from(schema.identities)
      .where(eq(schema.identities.subject, "sub-new"));
    expect(rows.map((row) => row.userId)).toEqual(["u-password"]);
  });

  it("refuses a Google account already linked to someone else", async () => {
    const result = await signin.linkProvider(
      claims("sub-linked", "linked@acme.test"),
      { ...link, linkUserId: "u-password" },
      identityOf("u-password"),
      ORIGIN,
    );
    expect(result).toEqual({ target: "/acme/settings/profile?google=taken" });
    const database = await db();
    const rows = await database
      .select()
      .from(schema.identities)
      .where(eq(schema.identities.subject, "sub-linked"));
    expect(rows.map((row) => row.userId)).toEqual(["u-linked"]);
  });

  it("refuses when the session at the callback is not the one that started the link", async () => {
    const someoneElse = await signin.linkProvider(
      claims("sub-x", "x@x.com"),
      { ...link, linkUserId: "u-password" },
      identityOf("u-linked"),
      ORIGIN,
    );
    const signedOut = await signin.linkProvider(
      claims("sub-x", "x@x.com"),
      { ...link, linkUserId: "u-password" },
      null,
      ORIGIN,
    );
    expect(someoneElse).toEqual({ target: "/login?error=sso_state" });
    expect(signedOut).toEqual({ target: "/login?error=sso_state" });
  });
});

describe("unlinking", () => {
  it("is refused when it would leave an account with no way in", async () => {
    await expect(
      identities.unlinkIdentity(identityOf("u-google-only"), "i-google-only"),
    ).rejects.toMatchObject({
      status: 409,
    });
    const listed = await identities.listIdentities("u-google-only");
    expect(listed.identities.map((row) => row.id)).toEqual(["i-google-only"]);
    expect(listed.has_password).toBe(false);
  });

  it("keeps the sign-in method if its audit write fails", async () => {
    const audit = await import("@/lib/bff/audit");
    const failure = vi
      .spyOn(audit, "writeAudit")
      .mockRejectedValueOnce(new Error("audit unavailable"));
    try {
      await expect(identities.unlinkIdentity(identityOf("u-linked"), "i-linked")).rejects.toThrow(
        "audit unavailable",
      );
    } finally {
      failure.mockRestore();
    }
    const listed = await identities.listIdentities("u-linked");
    expect(listed.identities.map((row) => row.id)).toContain("i-linked");
  });

  it("is allowed for an account that still has a password", async () => {
    const database = await db();
    await database.insert(schema.identities).values({
      id: "i-extra",
      userId: "u-linked",
      provider: "google",
      subject: "sub-extra",
      emailAtLink: "linked@acme.test",
    });
    await identities.unlinkIdentity(identityOf("u-linked"), "i-extra");
    const listed = await identities.listIdentities("u-linked");
    expect(listed.identities.map((row) => row.id)).toEqual(["i-linked"]);
  });

  it("is allowed for a password-less account that keeps another identity", async () => {
    const database = await db();
    await database.insert(schema.identities).values({
      id: "i-second",
      userId: "u-google-only",
      provider: "google",
      subject: "sub-g2",
      emailAtLink: "g@acme.test",
    });
    await identities.unlinkIdentity(identityOf("u-google-only"), "i-second");
  });

  it("answers 404 for someone else's identity", async () => {
    await expect(
      identities.unlinkIdentity(identityOf("u-password"), "i-linked"),
    ).rejects.toMatchObject({
      status: 404,
    });
  });
});
