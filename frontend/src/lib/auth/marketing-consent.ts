import "server-only";
import { and, eq, isNotNull, isNull } from "drizzle-orm";
import { ulid } from "ulidx";

import { db, schema, type Db } from "@/lib/db";
import { currentRequestContext } from "@/lib/telemetry/context";
import { traceIdOf } from "@/lib/telemetry/traceparent";

/**
 * Consent to product-update email (#1847).
 *
 * The privacy page allows service email only — sign-in, security, invitations —
 * so anything about the product needs the person's own yes. The rules this
 * module holds:
 *
 * - **Off until chosen.** `users.marketing_opt_in_at` is NULL unless the person
 *   ticked "Email me product updates and tips"; nothing defaults it, and the
 *   terms acceptance never implies it.
 * - **Only the person changes it**, from the three places they can see it: the
 *   founder step of /welcome, /join, and Settings → Profile.
 * - **Every change is audited**, in the same transaction as the change, and a
 *   request that changes nothing writes nothing — so the trail is a list of
 *   real decisions, each with where it was made.
 *
 * The column holds a time, not a flag, because "since when" is the question a
 * consent record has to answer.
 */

export const MARKETING_OPT_IN = "user.marketing_opt_in";
export const MARKETING_OPT_OUT = "user.marketing_opt_out";

/** Where the person made the choice. */
export type ConsentSource = "welcome" | "join" | "settings";

/** Who is recording it: always the person themselves. */
export interface ConsentActor {
  readonly userId: string;
  /** `user` or `super_admin`, as every other audit row records the actor. */
  readonly actingRole: string;
  /** The browser session, when there is one yet (Settings); null at sign-up. */
  readonly sessionId?: string | null | undefined;
}

type Writer = Pick<Db, "insert" | "update">;

/** The audit row for one change. The detail names the source only. */
export async function auditMarketingChoice(
  database: Pick<Db, "insert">,
  actor: ConsentActor,
  optIn: boolean,
  source: ConsentSource,
): Promise<void> {
  await database.insert(schema.audit).values({
    id: ulid().toLowerCase(),
    userId: actor.userId,
    actingRole: actor.actingRole,
    action: optIn ? MARKETING_OPT_IN : MARKETING_OPT_OUT,
    detail: { source },
    traceId: traceIdOf(currentRequestContext()?.traceparent),
    sessionId: actor.sessionId ?? null,
  });
}

/**
 * Apply a choice to an existing user, inside the caller's transaction.
 *
 * The UPDATE is conditional on the current state, so it changes a row only when
 * the choice is new, and two concurrent requests cannot both record the same
 * change. Returns whether anything changed.
 */
export async function applyMarketingChoice(
  database: Writer,
  actor: ConsentActor,
  optIn: boolean,
  source: ConsentSource,
  now: Date = new Date(),
): Promise<boolean> {
  const changed = await database
    .update(schema.users)
    .set({ marketingOptInAt: optIn ? now : null })
    .where(
      and(
        eq(schema.users.id, actor.userId),
        optIn ? isNull(schema.users.marketingOptInAt) : isNotNull(schema.users.marketingOptInAt),
      ),
    )
    .returning({ id: schema.users.id });
  if (changed.length === 0) return false;
  await auditMarketingChoice(database, actor, optIn, source);
  return true;
}

export interface MarketingChoice {
  readonly optedIn: boolean;
  /** When the current opt-in was given; null when not opted in. */
  readonly since: Date | null;
}

export async function readMarketingChoice(userId: string): Promise<MarketingChoice> {
  const database = await db();
  const rows = await database
    .select({ at: schema.users.marketingOptInAt })
    .from(schema.users)
    .where(eq(schema.users.id, userId))
    .limit(1);
  const at = rows[0]?.at ?? null;
  return { optedIn: at !== null, since: at };
}

/** Settings → Profile: opt in or withdraw, audited together with the change. */
export async function setMarketingChoice(
  actor: ConsentActor,
  optIn: boolean,
  source: ConsentSource,
  now: Date = new Date(),
): Promise<MarketingChoice> {
  const database = await db();
  await database.transaction(async (tx) => {
    await applyMarketingChoice(tx, actor, optIn, source, now);
  });
  return readMarketingChoice(actor.userId);
}
