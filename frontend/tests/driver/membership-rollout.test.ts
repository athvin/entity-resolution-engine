import { randomUUID } from "node:crypto";
import { and, eq, sql } from "drizzle-orm";
import { expect, it, vi } from "vitest";

process.env.ERWEB_DATABASE_URL ??= "postgresql://postgres:er@localhost:5433/postgres";
process.env.ERWEB_SESSION_SECRET = "test-session-secret-test-session-secret";
process.env.ERWEB_CREDENTIAL_KEY = Buffer.alloc(32).toString("base64");
process.env.ERSERVER_OPERATOR_TOKEN = "test";
const { db, schema } = await import("@/lib/db");
const { changeRole, removeMember } = await import("@/lib/bff/members");

it("both membership writers wait on the workspace lock and preserve one administrator", async () => {
  const database = await db();
  const org = "member-" + randomUUID();
  const first = randomUUID();
  const second = randomUUID();
  for (const id of [first, second]) {
    await database
      .insert(schema.users)
      .values({ id, email: id + "@example.test", displayName: id });
    await database.insert(schema.orgMembers).values({ org, userId: id, role: "admin" });
  }

  let changes!: Promise<PromiseSettledResult<void>[]>;
  await database.transaction(async (holder) => {
    // The incoming Rust writer uses this same two-part lock.
    await holder.execute(
      sql`select pg_advisory_xact_lock(hashtext('erweb.membership'), hashtext(${org}))`,
    );
    changes = Promise.allSettled([changeRole(org, first, "viewer"), removeMember(org, second)]);
    await vi.waitFor(
      async () => {
        const waiting = await database.execute(sql`select 1 from pg_locks
          where locktype = 'advisory' and not granted
            and classid = hashtext('erweb.membership')::oid
            and objid = hashtext(${org})::oid and objsubid = 2`);
        expect(waiting).toHaveLength(2);
      },
      { timeout: 6000 },
    );
  });
  const outcomes = await changes;
  expect(outcomes.filter((result) => result.status === "fulfilled")).toHaveLength(1);
  expect(outcomes.find((result) => result.status === "rejected")).toMatchObject({
    reason: { status: 409 },
  });
  const admins = await database
    .select()
    .from(schema.orgMembers)
    .where(and(eq(schema.orgMembers.org, org), eq(schema.orgMembers.role, "admin")));
  expect(admins).toHaveLength(1);
}, 15000);
