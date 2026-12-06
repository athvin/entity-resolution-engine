import "server-only";
import { createHash, randomBytes } from "node:crypto";
import { and, eq, gt, isNull } from "drizzle-orm";
import { cookies } from "next/headers";
import { ulid } from "ulidx";

import { db, schema } from "@/lib/db";
import { SESSION_COOKIE } from "./constants";

import type { Membership, SessionUser } from "./types";

const SESSION_DAYS = 30;
const SLIDE_AFTER_MS = 60 * 60 * 1000; // bump last-seen/expiry at most hourly

export type { Membership, SessionUser };

export interface Identity {
  sessionId: string;
  user: SessionUser;
  memberships: Membership[];
  impersonating: { org: string; role: Membership["role"]; expiresAt: Date } | null;
}

function tokenHash(token: string): string {
  return createHash("sha256").update(token).digest("hex");
}

function expiry(): Date {
  return new Date(Date.now() + SESSION_DAYS * 24 * 60 * 60 * 1000);
}

export interface SessionOptions {
  /**
   * End the session this long after it is created, and never slide it (#1401).
   * Without it a session lasts `SESSION_DAYS` and slides with activity.
   */
  readonly absoluteMs?: number | undefined;
}

/** Opaque 256-bit token; only its sha256 is stored. Returns the cookie value. */
export async function createSession(userId: string, options: SessionOptions = {}): Promise<string> {
  const token = randomBytes(32).toString("base64url");
  const database = await db();
  const absolute = options.absoluteMs !== undefined;
  await database.insert(schema.sessions).values({
    id: ulid().toLowerCase(),
    userId,
    tokenHash: tokenHash(token),
    expiresAt: absolute ? new Date(Date.now() + (options.absoluteMs ?? 0)) : expiry(),
    absoluteExpiry: absolute,
  });
  return token;
}

export async function destroySession(token: string): Promise<void> {
  const database = await db();
  await database.delete(schema.sessions).where(eq(schema.sessions.tokenHash, tokenHash(token)));
}

/** Resolve the cookie to a full identity, or null. Slides expiry lazily. */
export async function identityFromCookies(): Promise<Identity | null> {
  const jar = await cookies();
  const token = jar.get(SESSION_COOKIE)?.value;
  if (!token) return null;
  return identityFromToken(token);
}

/**
 * Resolve a session token to a full identity, or null when it is unknown,
 * expired or its user is disabled. An ordinary session's expiry slides at most
 * hourly; an absolute one's never moves.
 */
export async function identityFromToken(token: string): Promise<Identity | null> {
  const database = await db();
  const rows = await database
    .select({ session: schema.sessions, user: schema.users })
    .from(schema.sessions)
    .innerJoin(schema.users, eq(schema.sessions.userId, schema.users.id))
    .where(
      and(
        eq(schema.sessions.tokenHash, tokenHash(token)),
        gt(schema.sessions.expiresAt, new Date()),
        isNull(schema.users.disabledAt),
      ),
    )
    .limit(1);
  const row = rows[0];
  if (!row) return null;

  if (Date.now() - row.session.lastSeenAt.getTime() > SLIDE_AFTER_MS) {
    await database
      .update(schema.sessions)
      .set(
        row.session.absoluteExpiry
          ? { lastSeenAt: new Date() }
          : { lastSeenAt: new Date(), expiresAt: expiry() },
      )
      .where(eq(schema.sessions.id, row.session.id));
  }

  // A super admin granted by the staff domain (#1401) is one only on a session
  // that cannot outlive its 12 hours. The Google callback is the only thing
  // that creates such a user's sessions, and it always makes them absolute —
  // this holds the bound even if some later path forgets to.
  const isSuperAdmin =
    row.user.isSuperAdmin &&
    (row.user.superAdminSource !== "google_domain" || row.session.absoluteExpiry);

  const memberships = await database
    .select({ org: schema.orgMembers.org, role: schema.orgMembers.role })
    .from(schema.orgMembers)
    .where(eq(schema.orgMembers.userId, row.user.id))
    .orderBy(schema.orgMembers.org);

  const impersonation =
    row.session.impersonatingOrg &&
    row.session.impersonatedRole &&
    row.session.impersonationExpiresAt &&
    row.session.impersonationExpiresAt.getTime() > Date.now()
      ? {
          org: row.session.impersonatingOrg,
          role: row.session.impersonatedRole,
          expiresAt: row.session.impersonationExpiresAt,
        }
      : null;

  return {
    sessionId: row.session.id,
    user: {
      id: row.user.id,
      email: row.user.email,
      displayName: row.user.displayName,
      isSuperAdmin,
      superAdminSource: isSuperAdmin ? (row.user.superAdminSource ?? "manual") : null,
    },
    memberships,
    impersonating: impersonation,
  };
}

/** The cookie for a session; `maxAgeSeconds` matches an absolute session's life. */
export function sessionCookieOptions(maxAgeSeconds: number = SESSION_DAYS * 24 * 60 * 60) {
  return {
    httpOnly: true as const,
    sameSite: "lax" as const,
    // Secure by default. NODE_ENV is useless here (`next start` is always
    // "production", including on a laptop), so plain-HTTP environments — local
    // dev and the Playwright tiers — opt out explicitly.
    secure: process.env.ERWEB_INSECURE_COOKIES !== "1",
    path: "/",
    maxAge: maxAgeSeconds,
  };
}

export { SESSION_COOKIE };
