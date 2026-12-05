// @vitest-environment node
import { eq } from "drizzle-orm";
import { beforeAll, describe, expect, it, vi } from "vitest";

/**
 * Password-less users at the two routes that verify a password (#1398).
 *
 * The real route handlers over a real (PGlite) database; only the request
 * envelope (`respond`, which needs Next's request context), the session lookup
 * and the audit writer are stand-ins. argon2's `verify` is the real function,
 * wrapped so each case can count how many verifications it cost.
 *
 * The property under test is not just "the answer is 401". It is that a login
 * for an account with NO password cannot be told apart from a wrong password —
 * not by the body, not by the status, and not by doing less work: every failure
 * mode costs exactly one argon2 verification.
 */

process.env.ERWEB_DATABASE_URL = "pglite://memory";
process.env.ERWEB_SESSION_SECRET = "test-session-secret-test-session-secret";
process.env.ERWEB_CREDENTIAL_KEY = "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=";
process.env.ERSERVER_OPERATOR_TOKEN = "test-operator-token";
delete process.env.ERWEB_TEST_FIXTURES;

const state = vi.hoisted(() => ({
  verifications: 0,
  identityUserId: "",
}));

vi.mock("@node-rs/argon2", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@node-rs/argon2")>();
  return {
    ...actual,
    verify: (...args: Parameters<typeof actual.verify>) => {
      state.verifications += 1;
      return actual.verify(...args);
    },
  };
});

vi.mock("@/lib/bff/proxy", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/bff/proxy")>();
  return {
    ...actual,
    respond: async (run: () => Promise<Response>) => {
      try {
        return await run();
      } catch (error) {
        // The real envelope, so the bodies compared below are the ones a
        // browser would receive.
        if (error instanceof actual.BffFailure) return error.response();
        throw error;
      }
    },
    requireIdentity: () =>
      Promise.resolve({
        sessionId: "session-1",
        user: { id: state.identityUserId, email: "", displayName: "", isSuperAdmin: false },
        memberships: [],
        impersonating: null,
      }),
  };
});

vi.mock("@/lib/bff/audit", () => ({ writeAudit: () => Promise.resolve() }));

const { db, schema } = await import("@/lib/db");
const { hashPassword } = await import("@/lib/auth/password");
const login = await import("@/app/api/auth/login/route");
const password = await import("@/app/api/auth/password/route");

const PASSWORD = "correct horse battery staple";

async function attempt(email: string, pass: string) {
  state.verifications = 0;
  const response = await login.POST(
    new Request("http://local/api/auth/login", {
      method: "POST",
      body: JSON.stringify({ email, password: pass }),
    }),
  );
  return {
    status: response.status,
    body: (await response.json()) as unknown,
    verifications: state.verifications,
  };
}

beforeAll(async () => {
  const database = await db();
  await database.insert(schema.users).values([
    {
      id: "u-password",
      email: "password@acme.test",
      passwordHash: await hashPassword(PASSWORD),
      displayName: "Has a password",
    },
    {
      id: "u-google",
      email: "google@acme.test",
      passwordHash: null,
      displayName: "Google only",
    },
  ]);
  await database.insert(schema.orgMembers).values([
    { userId: "u-password", org: "acme", role: "viewer" },
    { userId: "u-google", org: "acme", role: "viewer" },
  ]);
});

describe("password login", () => {
  it("still signs in a user who has a password", async () => {
    const result = await attempt("password@acme.test", PASSWORD);
    expect(result.status).toBe(200);
    expect(result.body).toMatchObject({ ok: true, redirect: "/acme" });
  });

  it("refuses a password-less user exactly as it refuses a wrong password", async () => {
    const wrong = await attempt("password@acme.test", "not the password");
    const unknown = await attempt("nobody@acme.test", PASSWORD);
    expect(wrong.status).toBe(401);

    for (const guess of [PASSWORD, "null", "x".repeat(64)]) {
      const google = await attempt("google@acme.test", guess);
      expect(google).toEqual(wrong);
      expect(unknown).toEqual(wrong);
    }
  });

  it("costs one argon2 verification on every path, so timing tells nothing", async () => {
    expect((await attempt("password@acme.test", PASSWORD)).verifications).toBe(1);
    expect((await attempt("password@acme.test", "nope")).verifications).toBe(1);
    expect((await attempt("google@acme.test", "anything")).verifications).toBe(1);
    expect((await attempt("nobody@acme.test", "anything")).verifications).toBe(1);
  });
});

describe("changing your password", () => {
  async function change(userId: string, current: string) {
    state.identityUserId = userId;
    const response = await password.POST(
      new Request("http://local/api/auth/password", {
        method: "POST",
        body: JSON.stringify({ current_password: current, new_password: "a-brand-new-password" }),
      }),
    );
    return response.status;
  }

  it("is refused for an account with no password", async () => {
    expect(await change("u-google", "anything")).toBe(409);
    const database = await db();
    const [row] = await database
      .select({ hash: schema.users.passwordHash })
      .from(schema.users)
      .where(eq(schema.users.id, "u-google"));
    expect(row?.hash).toBeNull();
  });

  it("still requires the current password of an account that has one", async () => {
    expect(await change("u-password", "wrong current password")).toBe(403);
  });
});
