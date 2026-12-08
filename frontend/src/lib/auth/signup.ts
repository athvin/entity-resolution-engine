import "server-only";
import { and, count, eq, gt, gte, isNotNull, isNull, lt } from "drizzle-orm";
import { ulid } from "ulidx";

import { writeAnonymousAudit } from "@/lib/bff/audit";
import { operatorFetch } from "@/lib/bff/admin";
import { BffFailure } from "@/lib/bff/proxy";
import { db, schema } from "@/lib/db";
import { env } from "@/lib/env";
import { auditMarketingChoice } from "./marketing-consent";
import { isStaffAccount } from "./staff";
import type { PendingIdentity } from "./pending-identity";
import { isUsableSlug, slugFor } from "./workspace-slug";

/**
 * Self-serve signup (#1402): a founder — a verified Google account with no
 * invite and no account — creates a workspace and becomes its admin on the
 * free plan.
 *
 * Every rule the router (#1400) applied is applied AGAIN here, on the server,
 * before anything is created, because this endpoint can be called directly:
 * a person a pending invite is waiting for is sent to /join and never gets a
 * workspace (the duplicate-tenant failure), and a Google account that already
 * founded one gets no second.
 */

export type EntityType = "person" | "account";

export interface SignupInput {
  displayName: string;
  entityType: EntityType;
  /** The founder may accept a suggested slug instead of the derived one. */
  slug?: string | undefined;
  /** "Email me product updates and tips" (#1847): off unless ticked, and
   * independent of the terms. */
  marketingOptIn?: boolean | undefined;
}

/** Postgres `unique_violation`, as postgres.js and PGlite report it (possibly
 * wrapped by drizzle as the error's cause). */
function isUniqueViolation(error: unknown): boolean {
  for (let current: unknown = error; current; current = (current as { cause?: unknown }).cause) {
    if ((current as { code?: unknown }).code === "23505") return true;
  }
  return false;
}

const DAY_MS = 24 * 60 * 60 * 1000;

function startOfUtcDay(now: Date): Date {
  return new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate()));
}

async function slugTaken(slug: string): Promise<boolean> {
  const database = await db();
  const registered = await database
    .select({ org: schema.orgsRegistry.org })
    .from(schema.orgsRegistry)
    .where(eq(schema.orgsRegistry.org, slug))
    .limit(1);
  if (registered.length > 0) return true;
  try {
    await operatorFetch({ user: { email: "signup" } }, `/v1/orgs/${slug}`);
    return true;
  } catch (error) {
    if (error instanceof BffFailure && error.status === 404) return false;
    throw error;
  }
}

/** The first free `<slug>-2`, `-3`, …, for the refusal's suggestion. */
async function suggestionFor(slug: string): Promise<string | null> {
  for (let n = 2; n <= 9; n += 1) {
    const candidate = `${slug.slice(0, 45)}-${String(n)}`;
    if (isUsableSlug(candidate) && !(await slugTaken(candidate))) return candidate;
  }
  return null;
}

/** Refuse anything the router would not have sent to /welcome. */
async function assertFounder(identity: PendingIdentity): Promise<void> {
  // A pending identity is only ever sealed from verified claims (#1400).
  if (isStaffAccount({ ...identity, emailVerified: true }, env().ERWEB_STAFF_GOOGLE_DOMAIN)) {
    throw new BffFailure(403, "forbidden", "staff accounts do not found workspaces");
  }
  const database = await db();
  const invites = await database
    .select({ id: schema.invites.id })
    .from(schema.invites)
    .where(
      and(
        eq(schema.invites.email, identity.email),
        isNull(schema.invites.acceptedAt),
        gt(schema.invites.expiresAt, new Date()),
      ),
    )
    .limit(1);
  if (invites.length > 0) {
    throw new BffFailure(409, "conflict", "an invitation is waiting for you — join your team", {
      detail: { redirect: "/join" },
    });
  }
  const founded = await database
    .select({ org: schema.orgsRegistry.org })
    .from(schema.orgsRegistry)
    .where(eq(schema.orgsRegistry.foundedBySubject, identity.sub))
    .limit(1);
  if (founded.length > 0) {
    throw new BffFailure(409, "conflict", "you already have a workspace — sign in to reach it");
  }
  const account = await database
    .select({ id: schema.users.id })
    .from(schema.users)
    .where(eq(schema.users.email, identity.email))
    .limit(1);
  if (account.length > 0) {
    throw new BffFailure(
      409,
      "conflict",
      "this email has a password account — sign in with it, then link Google in Settings → Profile",
    );
  }
}

async function assertUnderDailyCap(now: Date): Promise<void> {
  const database = await db();
  const [today] = await database
    .select({ n: count() })
    .from(schema.orgsRegistry)
    .where(
      and(
        isNotNull(schema.orgsRegistry.foundedBySubject),
        gte(schema.orgsRegistry.registeredAt, startOfUtcDay(now)),
        lt(schema.orgsRegistry.registeredAt, new Date(startOfUtcDay(now).getTime() + DAY_MS)),
      ),
    );
  if ((today?.n ?? 0) >= env().ERWEB_SIGNUP_DAILY_CAP) {
    await writeAnonymousAudit("org.self_serve_capacity", { cap: env().ERWEB_SIGNUP_DAILY_CAP });
    throw new BffFailure(
      429,
      "conflict",
      "we're at capacity for new workspaces today — try tomorrow",
    );
  }
}

async function chooseSlug(input: SignupInput): Promise<string> {
  const slug = input.slug ?? slugFor(input.displayName);
  if (!isUsableSlug(slug)) {
    const suggestion = isUsableSlug(`${slug}-2`) ? await suggestionFor(slug) : null;
    throw new BffFailure(422, "validation", `"${slug}" can't be a workspace address`, {
      detail: { suggestion },
    });
  }
  if (await slugTaken(slug)) {
    throw new BffFailure(409, "conflict", `"${slug}" is taken`, {
      detail: { suggestion: await suggestionFor(slug) },
    });
  }
  return slug;
}

/**
 * Register the founder and the workspace: the user (no password, terms
 * accepted now, product updates only if asked for), the Google identity and
 * the registry row, in ONE transaction. Provisioning is the caller's next step (`provisionSelfServe`).
 *
 * The registry's unique index on the founder's subject is what makes "one
 * workspace per person" hold against two concurrent submits; its primary key
 * does the same for the slug.
 */
export async function registerFounder(
  identity: PendingIdentity,
  input: SignupInput,
  now: Date = new Date(),
): Promise<{ org: string; userId: string }> {
  await assertFounder(identity);
  await assertUnderDailyCap(now);
  const org = await chooseSlug(input);
  const database = await db();
  const userId = ulid().toLowerCase();
  try {
    await database.transaction(async (tx) => {
      await tx.insert(schema.users).values({
        id: userId,
        email: identity.email,
        passwordHash: null,
        displayName: identity.name ?? identity.email,
        termsAcceptedAt: now,
        marketingOptInAt: input.marketingOptIn === true ? now : null,
      });
      if (input.marketingOptIn === true) {
        await auditMarketingChoice(tx, { userId, actingRole: "user" }, true, "welcome");
      }
      await tx.insert(schema.identities).values({
        id: ulid().toLowerCase(),
        userId,
        provider: identity.provider,
        subject: identity.sub,
        emailAtLink: identity.email,
        hdAtLink: identity.hd,
        lastLoginAt: now,
      });
      await tx.insert(schema.orgsRegistry).values({
        org,
        displayName: input.displayName,
        provisionedByUser: userId,
        foundedBySubject: identity.sub,
        foundedEntityType: input.entityType,
        provisionState: "provisioning",
        registeredAt: now,
      });
    });
  } catch (error) {
    // A unique index refused it: this subject founded one meanwhile, or the
    // slug was taken meanwhile. Either way nothing was written. Anything else
    // is a real fault and must not be reported as a conflict.
    if (!isUniqueViolation(error)) throw error;
    throw new BffFailure(409, "conflict", "that workspace could not be created — try again");
  }
  return { org, userId };
}
