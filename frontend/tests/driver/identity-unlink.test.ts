import { randomUUID } from "node:crypto";
import { eq, sql } from "drizzle-orm";
import { expect, it, vi } from "vitest";

process.env.ERWEB_DATABASE_URL ??= "postgresql://postgres:er@localhost:5433/postgres";
process.env.ERWEB_SESSION_SECRET = "test-session-secret-test-session-secret";
process.env.ERWEB_CREDENTIAL_KEY = Buffer.alloc(32).toString("base64");
process.env.ERSERVER_OPERATOR_TOKEN = "test";

const { db, schema } = await import("@/lib/db");
const { listIdentities, unlinkIdentity } = await import("@/lib/db/pglite-identities");
const { hashPassword } = await import("@/lib/auth/password");
const { passwordWrite } = await import("@/lib/auth/password-write");

it("keeps one usable sign-in method when changes arrive together and audits each removal", async () => {
  const database = await db();
  const userId = randomUUID();
  const email = userId + "@example.test";
  const actor = {
    user: { id: userId, displayName: "Identity test", email, isSuperAdmin: false },
    sessionId: randomUUID(),
    memberships: [],
    impersonating: null,
  };
  await database
    .insert(schema.users)
    .values({ id: userId, email, displayName: actor.user.displayName });
  let removals: Promise<PromiseSettledResult<void>[]> = Promise.resolve([]);
  try {
    const ids = [randomUUID(), randomUUID()];
    await database.insert(schema.identities).values(
      ids.map((id) => ({
        id,
        userId,
        provider: "google",
        subject: id,
        emailAtLink: email,
      })),
    );
    await passwordWrite(database, userId, async (tx) => {
      removals = Promise.allSettled(ids.map((id) => unlinkIdentity(actor, id)));
      // Both requests have reached the account lock before either may change the account.
      await vi.waitFor(
        async () => {
          const waiters = await tx.execute(sql`select 1 from pg_locks where locktype = 'advisory'
          and classid = hashtext('erweb.password')::oid and objid = hashtext(${userId})::oid and not granted`);
          expect(waiters).toHaveLength(2);
        },
        { timeout: 4000 },
      );
    });
    const results = await removals;
    expect(results.filter((result) => result.status === "fulfilled")).toHaveLength(1);
    expect(results.find((result) => result.status === "rejected")).toMatchObject({
      reason: { status: 409 },
    });
    const { identities } = await listIdentities(userId);
    expect(identities).toHaveLength(1);
    const [method] = identities;
    if (!method) throw new Error("the account must retain its last provider");
    expect(ids).toContain(method.id);
    const events = await database
      .select()
      .from(schema.audit)
      .where(eq(schema.audit.userId, userId));
    expect(events).toMatchObject([
      {
        action: "auth.identity.unlink",
        userId,
        sessionId: actor.sessionId,
        detail: { provider: "google" },
      },
    ]);

    await database
      .update(schema.users)
      .set({ passwordHash: await hashPassword("fixture-password") })
      .where(eq(schema.users.id, userId));
    await unlinkIdentity(actor, method.id);
    expect(await listIdentities(userId)).toEqual({ identities: [], has_password: true });
    expect(
      await database.select().from(schema.audit).where(eq(schema.audit.userId, userId)),
    ).toHaveLength(2);
  } finally {
    await removals;
    await database.delete(schema.audit).where(eq(schema.audit.userId, userId));
    await database.delete(schema.users).where(eq(schema.users.id, userId));
  }
});
