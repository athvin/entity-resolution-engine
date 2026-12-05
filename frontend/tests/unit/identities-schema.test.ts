import { PGlite } from "@electric-sql/pglite";
import { sql } from "drizzle-orm";
import { drizzle } from "drizzle-orm/pglite";
import { migrate } from "drizzle-orm/pglite/migrator";
import { beforeAll, describe, expect, it } from "vitest";

import { hashPassword, verifyPassword } from "@/lib/auth/password";
import * as schema from "@/lib/db/schema";

import { ALL_MIGRATIONS, migrationsThrough } from "../support/staged-migrations";

/**
 * #1398's migrations against data the previous release wrote.
 *
 * The database is migrated through 0008 — the schema production runs before
 * this change — then seeded the way that release seeds users (a super admin and
 * a member, both with password hashes), and only then migrated the rest of the
 * way. So the backfill is tested against real rows, and "an existing password
 * login still works" against a hash written before the column became nullable.
 *
 * PGlite is the real Postgres engine compiled to WASM; the driver tier repeats
 * the same sequence on a real server (`tests/driver/identities-migration.test.ts`).
 */

const PASSWORD = "correct horse battery staple";
const client = new PGlite();
const database = drizzle(client, { schema });

async function insertIdentity(userId: string, subject: string): Promise<void> {
  await database.insert(schema.identities).values({
    id: `id-${subject}-${userId}`,
    userId,
    provider: "google",
    subject,
    emailAtLink: "someone@example.com",
    hdAtLink: null,
  });
}

beforeAll(async () => {
  await migrate(database, { migrationsFolder: migrationsThrough("0008_dark_hemingway") });
  const hash = await hashPassword(PASSWORD);
  // The previous release's columns only: super_admin_source does not exist yet.
  await client.query(
    `INSERT INTO erweb.users (id, email, password_hash, display_name, is_super_admin)
     VALUES ('u-root', 'admin@dupezone.com', $1, 'Root', true),
            ('u-member', 'member@acme.test', $1, 'Member', false)`,
    [hash],
  );
  await migrate(database, { migrationsFolder: ALL_MIGRATIONS });
});

describe("migrating a database the previous release wrote", () => {
  it("records every existing super admin as a manual grant, and nobody else", async () => {
    const rows = await database
      .select({
        id: schema.users.id,
        superAdmin: schema.users.isSuperAdmin,
        source: schema.users.superAdminSource,
      })
      .from(schema.users)
      .orderBy(schema.users.id);
    expect(rows).toEqual([
      { id: "u-member", superAdmin: false, source: null },
      { id: "u-root", superAdmin: true, source: "manual" },
    ]);
  });

  it("keeps an existing password login working", async () => {
    const [root] = await database
      .select({ hash: schema.users.passwordHash })
      .from(schema.users)
      .where(sql`${schema.users.email} = 'admin@dupezone.com'`);
    expect(await verifyPassword(root?.hash, PASSWORD)).toBe(true);
    expect(await verifyPassword(root?.hash, "not the password")).toBe(false);
  });

  it("leaves terms_accepted_at unset for existing users", async () => {
    const rows = await database
      .select({ accepted: schema.users.termsAcceptedAt })
      .from(schema.users);
    expect(rows.every((row) => row.accepted === null)).toBe(true);
  });
});

describe("password-less users", () => {
  it("can exist, and no password verifies against them", async () => {
    await database.insert(schema.users).values({
      id: "u-google",
      email: "founder@gmail.test",
      passwordHash: null,
      displayName: "Founder",
    });
    const [row] = await database
      .select({ hash: schema.users.passwordHash })
      .from(schema.users)
      .where(sql`${schema.users.id} = 'u-google'`);
    expect(row?.hash).toBeNull();
    for (const guess of ["", PASSWORD, "null", "undefined"]) {
      expect(await verifyPassword(row?.hash, guess)).toBe(false);
    }
  });
});

describe("erweb.identities", () => {
  it("refuses a second identity with the same (provider, subject)", async () => {
    await insertIdentity("u-member", "sub-shared");
    await expect(insertIdentity("u-root", "sub-shared")).rejects.toThrow();
  });

  it("allows one user several identities", async () => {
    await insertIdentity("u-root", "sub-root-1");
    await insertIdentity("u-root", "sub-root-2");
    const rows = await database
      .select({ subject: schema.identities.subject })
      .from(schema.identities)
      .where(sql`${schema.identities.userId} = 'u-root'`);
    expect(rows.map((row) => row.subject).sort()).toEqual(["sub-root-1", "sub-root-2"]);
  });

  it("disappears with its user", async () => {
    await insertIdentity("u-google", "sub-google");
    await database.delete(schema.users).where(sql`${schema.users.id} = 'u-google'`);
    const rows = await database
      .select()
      .from(schema.identities)
      .where(sql`${schema.identities.userId} = 'u-google'`);
    expect(rows).toEqual([]);
  });
});
