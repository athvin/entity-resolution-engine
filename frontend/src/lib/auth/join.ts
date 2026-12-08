import "server-only";
import { and, eq, gt, inArray, isNull } from "drizzle-orm";
import { ulid } from "ulidx";

import { applyInvite, hashToken } from "@/lib/bff/members";
import { BffFailure } from "@/lib/bff/proxy";
import { db, schema } from "@/lib/db";
import { applyMarketingChoice, auditMarketingChoice } from "./marketing-consent";
import type { Membership } from "./session";
import type { PendingIdentity } from "./pending-identity";

/**
 * Joining an existing workspace after Google sign-in (#1400).
 *
 * Every invite a person may join is one sent to their VERIFIED Google email,
 * matched exactly on the lowercased address. An invite link narrows that to
 * the one invite, but never widens it: a link whose invite was sent to another
 * address is refused by the router before anyone reaches here.
 */

export interface JoinableInvite {
  invite_id: string;
  org: string;
  org_name: string;
  role: Membership["role"];
  invited_by: string;
  expires_at: string;
}

/** The invites this identity may join now, and the ones that have expired. */
export async function joinableInvites(
  identity: Pick<PendingIdentity, "email" | "invite">,
): Promise<{ live: JoinableInvite[]; expired: JoinableInvite[] }> {
  const database = await db();
  const conditions = [eq(schema.invites.email, identity.email), isNull(schema.invites.acceptedAt)];
  if (identity.invite) conditions.push(eq(schema.invites.tokenHash, hashToken(identity.invite)));
  const rows = await database
    .select({
      invite: schema.invites,
      orgName: schema.orgsRegistry.displayName,
      inviterName: schema.users.displayName,
    })
    .from(schema.invites)
    .leftJoin(schema.orgsRegistry, eq(schema.orgsRegistry.org, schema.invites.org))
    .leftJoin(schema.users, eq(schema.users.email, schema.invites.invitedBy))
    .where(and(...conditions))
    .orderBy(schema.invites.org);
  const now = Date.now();
  const shaped = rows.map((row) => ({
    expired: row.invite.expiresAt.getTime() <= now,
    invite: {
      invite_id: row.invite.id,
      org: row.invite.org,
      org_name: row.orgName ?? row.invite.org,
      role: row.invite.role,
      invited_by: row.inviterName ?? row.invite.invitedBy,
      expires_at: row.invite.expiresAt.toISOString(),
    },
  }));
  return {
    live: shaped.filter((row) => !row.expired).map((row) => row.invite),
    expired: shaped.filter((row) => row.expired).map((row) => row.invite),
  };
}

/**
 * Join: in ONE transaction, re-check each chosen invite is still pending, for
 * this email and unexpired; create the user (no password) and the Google
 * identity if they do not exist yet; add the memberships; mark the invites
 * used. Then the caller creates the session.
 *
 * The invites are locked for the duration (`FOR UPDATE`), so two concurrent
 * submits cannot both accept them: the second waits, then finds them used and
 * is refused — one membership, never two.
 *
 * An account that already holds this email but not this Google identity is
 * refused: that is the never-auto-link rule, and the router turns it away
 * earlier; this is the same rule held at the point of writing.
 */
export async function joinInvites(
  identity: PendingIdentity,
  inviteIds: string[],
  options: { marketingOptIn?: boolean | undefined } = {},
): Promise<{ userId: string; isSuperAdmin: boolean; orgs: string[] }> {
  const optIn = options.marketingOptIn === true;
  const database = await db();
  return database.transaction(async (tx) => {
    const invites = await tx
      .select()
      .from(schema.invites)
      .where(
        and(
          inArray(schema.invites.id, inviteIds),
          eq(schema.invites.email, identity.email),
          isNull(schema.invites.acceptedAt),
          gt(schema.invites.expiresAt, new Date()),
        ),
      )
      .for("update");
    if (invites.length === 0 || invites.length !== new Set(inviteIds).size) {
      throw new BffFailure(409, "conflict", "that invitation is no longer pending");
    }

    const linked = await tx
      .select({ userId: schema.identities.userId })
      .from(schema.identities)
      .where(
        and(
          eq(schema.identities.provider, identity.provider),
          eq(schema.identities.subject, identity.sub),
        ),
      )
      .limit(1);
    const byEmail = await tx
      .select({ id: schema.users.id, isSuperAdmin: schema.users.isSuperAdmin })
      .from(schema.users)
      .where(eq(schema.users.email, identity.email))
      .limit(1);

    let userId: string;
    let isSuperAdmin = false;
    if (linked[0]) {
      userId = linked[0].userId;
      // An unticked box here is not a withdrawal — that is Settings' job — so
      // only a yes is applied to an account that already exists (#1847).
      if (optIn) await applyMarketingChoice(tx, { userId, actingRole: "user" }, true, "join");
    } else if (byEmail[0]) {
      throw new BffFailure(
        409,
        "conflict",
        "this email has a password account — sign in with it, then link Google in Settings → Profile",
      );
    } else {
      userId = ulid().toLowerCase();
      await tx.insert(schema.users).values({
        id: userId,
        email: identity.email,
        passwordHash: null,
        displayName: identity.name ?? identity.email,
        marketingOptInAt: optIn ? new Date() : null,
      });
      if (optIn) await auditMarketingChoice(tx, { userId, actingRole: "user" }, true, "join");
      await tx.insert(schema.identities).values({
        id: ulid().toLowerCase(),
        userId,
        provider: identity.provider,
        subject: identity.sub,
        emailAtLink: identity.email,
        hdAtLink: identity.hd,
        lastLoginAt: new Date(),
      });
    }
    if (byEmail[0]?.id === userId) isSuperAdmin = byEmail[0].isSuperAdmin;

    for (const invite of invites) await applyInvite(tx, invite, userId);
    return { userId, isSuperAdmin, orgs: invites.map((invite) => invite.org).sort() };
  });
}
