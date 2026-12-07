import "server-only";
import { z } from "zod";

import { seal, unseal } from "./sealed-cookie";

/**
 * A verified Google identity that has not become a user yet (#1400).
 *
 * The first-sign-in router decides where a new Google account goes — /join or
 * /welcome — but does NOT create the user row: that waits until the person
 * commits (Join, or finishing /welcome). Until then the verified claims ride
 * in this cookie, so abandoning either page leaves no orphan user behind.
 *
 * Sealed (`sealed-cookie.ts`): unreadable and unforgeable by the browser, and
 * dead after 15 minutes regardless of Max-Age. Path `/` because /join,
 * /welcome and their two API routes all read it; httpOnly, Lax and Secure
 * like the session cookie.
 */
export const PENDING_IDENTITY_COOKIE = "er_pending_identity";
export const PENDING_IDENTITY_MAX_AGE = 15 * 60;
const PURPOSE = "pending-identity";

const shape = z.object({
  sub: z.string().min(1),
  email: z.string().min(3),
  hd: z.string().nullable(),
  name: z.string().nullable(),
  /** The invite token the person arrived with, when they came from a link. */
  invite: z.string().nullable(),
});

export type PendingIdentity = z.infer<typeof shape>;

export function sealPendingIdentity(identity: PendingIdentity): string {
  return seal(PURPOSE, identity, PENDING_IDENTITY_MAX_AGE);
}

export function readPendingIdentity(value: string | undefined): PendingIdentity | null {
  return unseal(PURPOSE, value, shape);
}

export function pendingIdentityCookieOptions(maxAge: number = PENDING_IDENTITY_MAX_AGE) {
  return {
    httpOnly: true as const,
    sameSite: "lax" as const,
    secure: process.env.ERWEB_INSECURE_COOKIES !== "1",
    path: "/",
    maxAge,
  };
}
