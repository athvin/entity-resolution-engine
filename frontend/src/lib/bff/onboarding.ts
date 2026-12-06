import "server-only";
import { and, eq } from "drizzle-orm";

import { db, schema, type Db } from "@/lib/db";
import {
  TOUR_VERSIONS,
  type OnboardingPatch,
  type OnboardingState,
  type TourKind,
} from "@/lib/domain/onboarding";

/**
 * First-run state, stored (#1404): one row per (user, workspace, tour kind),
 * written at the moment the membership is created and never before.
 *
 * - **Who writes the row.** The founder path (`provisionSelfServe`) writes
 *   `founder`; accepting an invite, by link or by Join after Google sign-in
 *   (`applyInvite`), writes `member`. Those two are every place a membership
 *   is created. A membership that predates this has no row, so its user is
 *   never offered a tour they did not ask for.
 * - **Rows are written whatever `ERWEB_TOURS_ENABLED` says.** The flag hides
 *   the offer; it does not lose the fact that someone is new here.
 * - **The server stamps every time.** The browser says what happened; when it
 *   happened is this clock's.
 */

type Row = typeof schema.userOnboarding.$inferSelect;

function toState(row: Row): OnboardingState {
  return {
    kind: row.tourKind,
    version: row.tourVersion,
    offeredAt: row.offeredAt?.toISOString() ?? null,
    startedAt: row.startedAt?.toISOString() ?? null,
    completedAt: row.completedAt?.toISOString() ?? null,
    dismissedAt: row.dismissedAt?.toISOString() ?? null,
    lastStep: row.lastStep,
  };
}

/**
 * Note that a new membership is first-time in its workspace. Idempotent, so a
 * retried provisioning or a double-submitted Join writes one row.
 */
export async function recordOnboarding(
  database: Pick<Db, "insert">,
  input: { userId: string; org: string; kind: TourKind },
): Promise<void> {
  await database
    .insert(schema.userOnboarding)
    .values({
      userId: input.userId,
      org: input.org,
      tourKind: input.kind,
      tourVersion: TOUR_VERSIONS[input.kind],
    })
    .onConflictDoNothing();
}

/** The reader's state in one workspace, or `null` when they have none. A
 * founder's row wins over a member's, should both ever exist. */
export async function readOnboarding(userId: string, org: string): Promise<OnboardingState | null> {
  const database = await db();
  const rows = await database
    .select()
    .from(schema.userOnboarding)
    .where(and(eq(schema.userOnboarding.userId, userId), eq(schema.userOnboarding.org, org)));
  const row = rows.find((r) => r.tourKind === "founder") ?? rows[0];
  return row ? toState(row) : null;
}

/** What the card calls the workspace: its display name, as Join shows it
 * (#1400), or the slug for a workspace the registry does not know. */
export async function workspaceName(org: string): Promise<string> {
  const database = await db();
  const [row] = await database
    .select({ name: schema.orgsRegistry.displayName })
    .from(schema.orgsRegistry)
    .where(eq(schema.orgsRegistry.org, org))
    .limit(1);
  return row?.name ?? org;
}

/**
 * Apply what the browser reports, and return the row as it now stands; `null`
 * when there is no row to change, which is the answer for every membership
 * that predates first-run state: replaying a tour there records nothing.
 *
 * - `offered` stamps the first offer. On a row from an older version of the
 *   tour it starts the row over at the current one: that is the "offered once
 *   more" a version bump promises.
 * - `started`, `completed` and `dismissed` keep their first time.
 * - `lastStep` is wherever the reader is now, so a tour resumes there.
 */
export async function patchOnboarding(
  userId: string,
  patch: OnboardingPatch,
  now: Date = new Date(),
): Promise<OnboardingState | null> {
  const database = await db();
  const key = and(
    eq(schema.userOnboarding.userId, userId),
    eq(schema.userOnboarding.org, patch.org),
    eq(schema.userOnboarding.tourKind, patch.kind),
  );
  const [row] = await database.select().from(schema.userOnboarding).where(key).limit(1);
  if (!row) return null;

  const set: Partial<Row> = {};
  const startsOver = patch.offered === true && row.tourVersion < TOUR_VERSIONS[patch.kind];
  if (startsOver) {
    Object.assign(set, {
      tourVersion: TOUR_VERSIONS[patch.kind],
      offeredAt: now,
      startedAt: null,
      completedAt: null,
      dismissedAt: null,
      lastStep: null,
    });
  } else if (patch.offered && row.offeredAt === null) {
    set.offeredAt = now;
  }
  const fresh = startsOver ? null : row;
  if (patch.started && !fresh?.startedAt) set.startedAt = now;
  if (patch.completed && !fresh?.completedAt) set.completedAt = now;
  if (patch.dismissed && !fresh?.dismissedAt) set.dismissedAt = now;
  if (patch.lastStep !== undefined) set.lastStep = patch.lastStep;
  if (Object.keys(set).length === 0) return toState(row);

  const [after] = await database.update(schema.userOnboarding).set(set).where(key).returning();
  return after ? toState(after) : null;
}
