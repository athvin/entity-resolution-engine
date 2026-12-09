import { randomUUID } from "node:crypto";
import { eq } from "drizzle-orm";
import { expect, it } from "vitest";

process.env.ERWEB_DATABASE_URL ??= "postgresql://postgres:er@localhost:5433/postgres";
process.env.ERWEB_SESSION_SECRET = "test-session-secret-test-session-secret";
process.env.ERWEB_CREDENTIAL_KEY = Buffer.alloc(32).toString("base64");
process.env.ERSERVER_OPERATOR_TOKEN = "test";

const { db, schema } = await import("@/lib/db");
const { confirmPasswordReset, createPasswordReset } = await import("@/lib/bff/members");
const { createSession } = await import("@/lib/auth/session");

it("commits one new password and revokes the old session when confirmations overlap", async () => {
  const database = await db();
  const id = randomUUID();
  const email = id + "@example.test";
  await database
    .insert(schema.users)
    .values({ id, email, displayName: "Test", passwordHash: "original" });
  try {
    await createSession(id);
    const link = await createPasswordReset(email);
    if (!link) throw new Error("expected a reset link for this new account");

    let started = 0;
    const gate = Promise.withResolvers<boolean>();
    const hash = async (value: string) => {
      if (++started === 2) gate.resolve(true);
      await gate.promise;
      return "hash-" + value;
    };
    const passwords = ["first replacement", "second replacement"] as const;
    const outcomes = await Promise.allSettled(
      passwords.map((p) => confirmPasswordReset(link.token, p, hash)),
    );
    expect(outcomes.filter((outcome) => outcome.status === "fulfilled")).toHaveLength(1);
    expect(outcomes.find((outcome) => outcome.status === "rejected")).toMatchObject({
      reason: { status: 404 },
    });
    const [user] = await database.select().from(schema.users).where(eq(schema.users.id, id));
    const winner = outcomes[0]?.status === "fulfilled" ? passwords[0] : passwords[1];
    expect(user?.passwordHash).toBe("hash-" + winner);
    expect(
      await database.select().from(schema.sessions).where(eq(schema.sessions.userId, id)),
    ).toHaveLength(0);
  } finally {
    await database.delete(schema.passwordResets).where(eq(schema.passwordResets.userId, id));
    await database.delete(schema.sessions).where(eq(schema.sessions.userId, id));
    await database.delete(schema.users).where(eq(schema.users.id, id));
  }
});
