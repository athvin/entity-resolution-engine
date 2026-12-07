import { randomUUID } from "node:crypto";
import { eq, sql } from "drizzle-orm";
import { expect, it, vi } from "vitest";

process.env.ERWEB_DATABASE_URL ??= "postgresql://postgres:er@localhost:5433/postgres";
process.env.ERWEB_SESSION_SECRET = "test-session-secret-test-session-secret";
process.env.ERWEB_CREDENTIAL_KEY = Buffer.alloc(32).toString("base64");
process.env.ERSERVER_OPERATOR_TOKEN = "test";
const { db, schema } = await import("@/lib/db");
const { createInvite, acceptInvite } = await import("@/lib/bff/members");

it("cannot issue another invite while its predecessor is being accepted", async () => {
  const d = await db();
  const org = "invite-race-" + randomUUID();
  const email = randomUUID() + "@example.test";
  await d.insert(schema.orgsRegistry).values({ org, displayName: "Invite race" });
  const previous = await createInvite(org, email, "viewer", "test");
  let unlock!: () => void;
  let locked!: () => void;
  const hold = new Promise<void>((resolve) => {
    unlock = resolve;
  });
  const ready = new Promise<void>((resolve) => {
    locked = resolve;
  });
  const accepted = acceptInvite(previous.token, "test-password-long", null, async () => {
    locked();
    await hold;
    return "test-hash";
  });
  await ready;
  const issued = createInvite(org, email, "admin", "test").then(
    () => "issued",
    (error: unknown) => error,
  );
  try {
    // Observe the competing DELETE blocked on the acceptance transaction before releasing it.
    await vi.waitFor(
      async () => {
        const waiting = await d.execute(sql`select 1 from pg_stat_activity
        where datname = current_database() and wait_event_type = 'Lock'
        and query like 'delete from "erweb"."invites"%'`);
        expect(waiting).toHaveLength(1);
      },
      { timeout: 4000 },
    );
  } finally {
    unlock();
  }
  await accepted;
  expect(await issued).toMatchObject({ status: 409 });
  const invites = await d.select().from(schema.invites).where(eq(schema.invites.org, org));
  expect(invites).toHaveLength(1);
  expect(invites[0]?.acceptedAt).toBeInstanceOf(Date);
});
