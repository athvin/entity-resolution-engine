import "server-only";
import { z } from "zod";

import { seal, unseal } from "./sealed-cookie";

/**
 * A verified provider identity that has not become a user yet (#1400). Only
 * the first-sign-in router seals one, and only from claims whose email the
 * provider verified (#1843).
 *
 * The first-sign-in router decides where a new account goes — /join or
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
  /** The registry provider whose account this is (#1843): the identity row is
   * written for `(provider, sub)`. A cookie sealed before the registry carried
   * none, and every one of those was Google's. */
  provider: z.string().min(1).default("google"),
  sub: z.string().min(1),
  email: z.string().min(3),
  hd: z.string().nullable(),
  name: z.string().nullable(),
  /** The invite token the person arrived with, when they came from a link. */
  invite: z.string().nullable(),
});

export type PendingIdentity = z.output<typeof shape>;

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
