import "server-only";
import { createCipheriv, createDecipheriv, hkdfSync, randomBytes } from "node:crypto";
import type { z } from "zod";

import { env } from "@/lib/env";

/**
 * Short-lived, tamper-proof, confidential cookie values (#1399).
 *
 * The SSO flow has to carry state between two requests with no session yet: a
 * PKCE verifier, the `state` and `nonce` it sent to Google, where to land
 * afterwards. Kept in the browser, that state must be:
 *
 * - **unforgeable** — a `next` or an intent the server did not write must not
 *   be accepted back;
 * - **confidential** — the PKCE verifier is the secret that makes a stolen
 *   authorization code useless, so it must not be readable even by the browser
 *   that holds it;
 * - **expiring on its own** — a cookie's Max-Age is a request to the browser,
 *   not a guarantee, so the deadline is inside the sealed value too;
 * - **bound to its purpose** — a value sealed for one cookie must not open as
 *   another (the SSO state and #1400's pending identity share this module).
 *
 * AES-256-GCM gives the first two at once. The key is derived from
 * ERWEB_SESSION_SECRET with HKDF and a per-purpose label, and the purpose is
 * also the GCM additional data, which gives the fourth.
 *
 * Format: `base64url(iv).base64url(ciphertext).base64url(tag)`.
 */

/** GCM's full 128-bit tag. */
const TAG_BYTES = 16;

function key(purpose: string): Buffer {
  return Buffer.from(
    hkdfSync("sha256", env().ERWEB_SESSION_SECRET, "", `er-sealed-cookie:${purpose}`, 32),
  );
}

/** Seal `payload` for `purpose`, valid for `maxAgeSeconds` from now. */
export function seal(purpose: string, payload: object, maxAgeSeconds: number): string {
  const iv = randomBytes(12);
  const cipher = createCipheriv("aes-256-gcm", key(purpose), iv, { authTagLength: TAG_BYTES });
  cipher.setAAD(Buffer.from(purpose, "utf8"));
  const body = JSON.stringify({ payload, exp: Date.now() + maxAgeSeconds * 1000 });
  const ciphertext = Buffer.concat([cipher.update(body, "utf8"), cipher.final()]);
  return [iv, ciphertext, cipher.getAuthTag()].map((part) => part.toString("base64url")).join(".");
}

/**
 * Open a value sealed for `purpose`, or null.
 *
 * Null for every failure — absent, malformed, tampered, sealed for another
 * purpose or with another secret, expired, or not the expected shape — because
 * the caller's answer is the same in each case and a finer distinction would
 * only help someone probing it.
 */
export function unseal<T>(
  purpose: string,
  value: string | undefined,
  shape: z.ZodType<T>,
  now: number = Date.now(),
): T | null {
  if (!value) return null;
  const parts = value.split(".");
  if (parts.length !== 3) return null;
  const [iv, ciphertext, tag] = parts.map((part) => Buffer.from(part, "base64url"));
  if (!iv || !ciphertext || !tag || iv.length !== 12 || tag.length !== TAG_BYTES) return null;
  try {
    // The tag length is pinned, not inferred from the tag supplied: GCM
    // would otherwise accept a truncated tag, which is a forgery vector.
    const decipher = createDecipheriv("aes-256-gcm", key(purpose), iv, {
      authTagLength: TAG_BYTES,
    });
    decipher.setAAD(Buffer.from(purpose, "utf8"));
    decipher.setAuthTag(tag);
    const body = Buffer.concat([decipher.update(ciphertext), decipher.final()]).toString("utf8");
    const parsed = JSON.parse(body) as { payload?: unknown; exp?: unknown };
    if (typeof parsed.exp !== "number" || parsed.exp <= now) return null;
    const result = shape.safeParse(parsed.payload);
    return result.success ? result.data : null;
  } catch {
    return null;
  }
}
