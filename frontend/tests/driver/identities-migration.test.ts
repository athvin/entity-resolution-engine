import { randomBytes } from "node:crypto";

import { drizzle } from "drizzle-orm/postgres-js";
import { migrate } from "drizzle-orm/postgres-js/migrator";
import postgres from "postgres";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

import { hashPassword, verifyPassword } from "@/lib/auth/password";

import { ALL_MIGRATIONS, migrationsThrough } from "../support/staged-migrations";

/**
 * #1398's migrations, on a real PostgreSQL, over the data the previous release
 * wrote — the driver-tier half of `tests/unit/identities-schema.test.ts`.
 *
 * A scratch database is created for the run, because the shared one has every
 * migration applied already (`pnpm db:migrate` runs before this tier) and the
 * point is to start from the schema production runs today: migrations
 * 0000–0008. The previous release's rows go in — `admin@dupezone.com` as a
 * super admin with a real argon2 hash, and a member — and only then does the
 * real migrator apply the rest. The database is dropped afterwards.
 */

const BASE_URL =
  process.env.ERWEB_DATABASE_URL ?? "postgresql://postgres:er@localhost:5433/postgres";
const SCRATCH = `erweb_stage_${randomBytes(4).toString("hex")}`;
const PASSWORD = "the operator's existing password";

const admin = postgres(BASE_URL, { max: 1, onnotice: () => undefined });
let sql: postgres.Sql;

beforeAll(async () => {
  await admin.unsafe(`CREATE DATABASE ${SCRATCH}`);
  const url = new URL(BASE_URL);
  url.pathname = `/${SCRATCH}`;
  sql = postgres(url.toString(), { max: 1, onnotice: () => undefined });
  const database = drizzle(sql);

  await migrate(database, { migrationsFolder: migrationsThrough("0008_dark_hemingway") });
  const hash = await hashPassword(PASSWORD);
  await sql`
    INSERT INTO erweb.users (id, email, password_hash, display_name, is_super_admin)
    VALUES ('u-root', 'admin@dupezone.com', ${hash}, 'Operator', true),
           ('u-member', 'member@acme.test', ${hash}, 'Member', false)`;
  await migrate(database, { migrationsFolder: ALL_MIGRATIONS });
});

afterAll(async () => {
  await sql.end();
  await admin.unsafe(`DROP DATABASE IF EXISTS ${SCRATCH}`);
  await admin.end();
});

describe("erweb migrations over the previous release's data, on PostgreSQL", () => {
  it("keeps admin@dupezone.com's password login working", async () => {
    const [row] = await sql<{ password_hash: string | null }[]>`
      SELECT password_hash FROM erweb.users WHERE email = 'admin@dupezone.com'`;
    expect(await verifyPassword(row?.password_hash, PASSWORD)).toBe(true);
    expect(await verifyPassword(row?.password_hash, "a guess")).toBe(false);
  });

  it("backfills super_admin_source = manual for every existing super admin only", async () => {
    const rows = await sql<{ id: string; super_admin_source: string | null }[]>`
      SELECT id, super_admin_source FROM erweb.users ORDER BY id`;
    expect(rows.map((row) => [row.id, row.super_admin_source])).toEqual([
      ["u-member", null],
      ["u-root", "manual"],
    ]);
  });

  it("accepts a user with no password", async () => {
    await sql`
      INSERT INTO erweb.users (id, email, password_hash, display_name)
      VALUES ('u-google', 'founder@gmail.test', NULL, 'Founder')`;
    const [row] = await sql<{ password_hash: string | null }[]>`
      SELECT password_hash FROM erweb.users WHERE id = 'u-google'`;
    expect(row?.password_hash).toBeNull();
  });

  it("refuses a second identity for the same (provider, subject)", async () => {
    await sql`
      INSERT INTO erweb.identities (id, user_id, provider, subject, email_at_link)
      VALUES ('i-1', 'u-member', 'google', 'sub-1', 'member@acme.test')`;
    await expect(sql`
      INSERT INTO erweb.identities (id, user_id, provider, subject, email_at_link)
      VALUES ('i-2', 'u-root', 'google', 'sub-1', 'admin@dupezone.com')`).rejects.toMatchObject({
      code: "23505",
    });
  });

  it("deletes a user's identities with the user", async () => {
    await sql`
      INSERT INTO erweb.identities (id, user_id, provider, subject, email_at_link)
      VALUES ('i-3', 'u-google', 'google', 'sub-google', 'founder@gmail.test')`;
    await sql`DELETE FROM erweb.users WHERE id = 'u-google'`;
    const rows = await sql`SELECT id FROM erweb.identities WHERE user_id = 'u-google'`;
    expect(rows).toHaveLength(0);
  });
});
