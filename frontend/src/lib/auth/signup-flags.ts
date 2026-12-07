import "server-only";

import { env } from "@/lib/env";
import { googleSsoEnabled } from "./google-sso";

/**
 * Self-serve signup is offered only where Google sign-in is too: signup is
 * Google-only (epic #1396, decision 2 — production cannot send verification
 * mail), so the signup flag alone must not open a door with no way through it.
 */
export function selfServeSignupEnabled(): boolean {
  try {
    return googleSsoEnabled() && env().ERWEB_SELF_SERVE_SIGNUP_ENABLED;
  } catch {
    return false;
  }
}
