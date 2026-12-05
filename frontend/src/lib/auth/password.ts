import "server-only";
import { hash, verify } from "@node-rs/argon2";

// OWASP's argon2id first-choice parameters (19 MiB, t=2, p=1).
const OPTIONS = { memoryCost: 19_456, timeCost: 2, parallelism: 1 };

/**
 * A real argon2id hash, at the same parameters, of a random secret nobody kept
 * (#1398). Verifying against it costs exactly what a real verification costs
 * and can never succeed, so a login for an unknown address or for an account
 * with no password (Google sign-in only) takes the same path and the same time
 * as a wrong password. A constant rather than a hash computed at first use, so
 * the first such login is not measurably slower than the rest.
 */
const DECOY_HASH =
  "$argon2id$v=19$m=19456,t=2,p=1$HUSSr+3e42DcFMGCd7vStQ$pOFmxoIIBzYDHgvCkPQQBlTkDHfqN3b5Wphs5jCiMwk";

export function hashPassword(password: string): Promise<string> {
  return hash(password, OPTIONS);
}

/**
 * True only when `passwordHash` is a hash of `password`.
 *
 * A missing hash — no such user, or a user with no password — verifies against
 * the decoy and returns false, so every failure costs one argon2 verification.
 */
export async function verifyPassword(
  passwordHash: string | null | undefined,
  password: string,
): Promise<boolean> {
  try {
    const matched = await verify(passwordHash ?? DECOY_HASH, password, OPTIONS);
    return matched && passwordHash != null;
  } catch {
    return false;
  }
}
