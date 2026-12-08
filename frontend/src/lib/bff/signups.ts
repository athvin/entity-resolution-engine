import "server-only";
import {
  and,
  count,
  desc,
  eq,
  exists,
  gte,
  inArray,
  isNotNull,
  lt,
  max,
  sql,
  type SQL,
} from "drizzle-orm";

import type { Identity } from "@/lib/auth/session";
import { db, schema, type Db } from "@/lib/db";
import {
  companyDomain,
  filterForAudit,
  PASSWORD_METHOD,
  SIGNUPS_EXPORT_MAX,
  type SignupFilter,
  type SignupRow,
} from "@/lib/domain/signups";
import { writeAudit } from "./audit";
import { csvRow } from "./csv";
import { BffFailure } from "./proxy";

/**
 * The staff Sign-ups view and its export (#1846), over erweb's own tables:
 * `users`, the sign-in methods in `identities`, the memberships in
 * `org_members` (named from `orgs_registry`), and `sessions` for when someone
 * last signed in. Read-only, except the export's audit row.
 *
 * "Last sign-in" is the latest of a Google identity's `last_login_at` and the
 * newest session row still held. Nothing records a password sign-in
 * separately, and this view does not start recording one: a password account
 * that signed out reads as its last session, or "—".
 */

export const SIGNUPS_EXPORT_ACTION = "admin.signups.export";

const DAY_MS = 24 * 60 * 60 * 1000;

function startOf(day: string): Date {
  return new Date(`${day}T00:00:00Z`);
}

function conditions(database: Db, filter: SignupFilter): SQL | undefined {
  const users = schema.users;
  const clauses: SQL[] = [];
  if (filter.from) clauses.push(gte(users.createdAt, startOf(filter.from)));
  // `to` is inclusive: everything before the start of the next day.
  if (filter.to) clauses.push(lt(users.createdAt, new Date(startOf(filter.to).getTime() + DAY_MS)));
  if (filter.optedIn) clauses.push(isNotNull(users.marketingOptInAt));
  if (filter.provider === PASSWORD_METHOD) {
    clauses.push(isNotNull(users.passwordHash));
  } else if (filter.provider) {
    clauses.push(
      exists(
        database
          .select({ one: sql`1` })
          .from(schema.identities)
          .where(
            and(
              eq(schema.identities.userId, users.id),
              eq(schema.identities.provider, filter.provider),
            ),
          ),
      ),
    );
  }
  return clauses.length > 0 ? and(...clauses) : undefined;
}

function latest(...dates: (Date | null | undefined)[]): Date | null {
  let best: Date | null = null;
  for (const date of dates) if (date && (!best || date > best)) best = date;
  return best;
}

/** Fill in each user's methods, workspaces and last sign-in, in three queries. */
async function assemble(
  users: {
    id: string;
    email: string;
    displayName: string;
    createdAt: Date;
    marketingOptInAt: Date | null;
    hasPassword: boolean;
  }[],
): Promise<SignupRow[]> {
  if (users.length === 0) return [];
  const database = await db();
  const ids = users.map((user) => user.id);
  const [identities, memberships, sessions] = await Promise.all([
    database
      .select({
        userId: schema.identities.userId,
        provider: schema.identities.provider,
        hd: schema.identities.hdAtLink,
        lastLoginAt: schema.identities.lastLoginAt,
      })
      .from(schema.identities)
      .where(inArray(schema.identities.userId, ids)),
    database
      .select({
        userId: schema.orgMembers.userId,
        org: schema.orgMembers.org,
        role: schema.orgMembers.role,
        name: schema.orgsRegistry.displayName,
      })
      .from(schema.orgMembers)
      .leftJoin(schema.orgsRegistry, eq(schema.orgsRegistry.org, schema.orgMembers.org))
      .where(inArray(schema.orgMembers.userId, ids)),
    database
      .select({ userId: schema.sessions.userId, at: max(schema.sessions.createdAt) })
      .from(schema.sessions)
      .where(inArray(schema.sessions.userId, ids))
      .groupBy(schema.sessions.userId),
  ]);

  return users.map((user) => {
    const own = identities.filter((identity) => identity.userId === user.id);
    const providers = [...new Set(own.map((identity) => identity.provider))].sort();
    if (user.hasPassword) providers.push(PASSWORD_METHOD);
    const lastSession = sessions.find((session) => session.userId === user.id)?.at ?? null;
    const lastSignIn = latest(lastSession, ...own.map((identity) => identity.lastLoginAt));
    return {
      id: user.id,
      email: user.email,
      display_name: user.displayName,
      providers,
      company_domain: companyDomain(
        user.email,
        own.map((identity) => identity.hd),
      ),
      workspaces: memberships
        .filter((membership) => membership.userId === user.id)
        .map(({ org, name, role }) => ({ org, name, role }))
        .sort((a, b) => a.org.localeCompare(b.org)),
      created_at: user.createdAt.toISOString(),
      last_sign_in_at: lastSignIn?.toISOString() ?? null,
      marketing_opt_in_at: user.marketingOptInAt?.toISOString() ?? null,
    };
  });
}

/** One page of sign-ups, newest first, with the filtered total. */
export async function listSignups(
  filter: SignupFilter,
  { limit, offset }: { limit: number; offset: number },
): Promise<{ rows: SignupRow[]; total: number }> {
  const database = await db();
  const where = conditions(database, filter);
  const [counted] = await database.select({ n: count() }).from(schema.users).where(where);
  const users = await database
    .select({
      id: schema.users.id,
      email: schema.users.email,
      displayName: schema.users.displayName,
      createdAt: schema.users.createdAt,
      marketingOptInAt: schema.users.marketingOptInAt,
      // Whether a password is set — never the hash itself.
      hasPassword: sql<boolean>`${schema.users.passwordHash} is not null`,
    })
    .from(schema.users)
    .where(where)
    .orderBy(desc(schema.users.createdAt), desc(schema.users.id))
    .limit(limit)
    .offset(offset);
  return { rows: await assemble(users), total: counted?.n ?? 0 };
}

/** Every sign-in method in use, for the provider filter. */
export async function signupProviders(): Promise<string[]> {
  const database = await db();
  const rows = await database
    .selectDistinct({ provider: schema.identities.provider })
    .from(schema.identities);
  return [...new Set([...rows.map((row) => row.provider), PASSWORD_METHOD])].sort();
}

export const SIGNUP_CSV_COLUMNS = [
  "email",
  "display_name",
  "sign_in_methods",
  "company_domain",
  "workspaces",
  "created_at",
  "last_sign_in_at",
  "marketing_opt_in_at",
] as const;

/**
 * The CSV for a set of rows: RFC-4180 quoting, and every cell formula-guarded
 * by the shared `csvCell` — a display name is whatever a person typed, and the
 * person opening this file is staff on their own workstation.
 */
export function signupsCsv(rows: readonly SignupRow[]): string {
  const lines = [
    csvRow(SIGNUP_CSV_COLUMNS),
    ...rows.map((row) =>
      csvRow([
        row.email,
        row.display_name,
        row.providers.join("; "),
        row.company_domain,
        row.workspaces.map((w) => `${w.org} (${w.role})`).join("; "),
        row.created_at,
        row.last_sign_in_at,
        row.marketing_opt_in_at,
      ]),
    ),
  ];
  return lines.join("\r\n") + "\r\n";
}

/**
 * Export the filtered set, and record that it happened: who, when (the row's
 * own time), the filter and the row count. The audit row is written before the
 * file is handed over, so an export that could not be recorded is not served.
 */
export async function exportSignups(
  identity: Identity,
  filter: SignupFilter,
): Promise<{ csv: string; rows: number }> {
  const { rows, total } = await listSignups(filter, {
    limit: SIGNUPS_EXPORT_MAX,
    offset: 0,
  });
  if (total > SIGNUPS_EXPORT_MAX) {
    throw new BffFailure(
      422,
      "validation",
      `that is ${String(total)} people — narrow the dates to export at most ${String(SIGNUPS_EXPORT_MAX)}`,
    );
  }
  await writeAudit(identity, SIGNUPS_EXPORT_ACTION, {
    filter: filterForAudit(filter),
    rows: rows.length,
  });
  return { csv: signupsCsv(rows), rows: rows.length };
}
