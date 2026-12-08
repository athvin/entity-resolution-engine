import "server-only";

import { env } from "@/lib/env";
import { enabledSsoChoices } from "./sso-config";

/**
 * Self-serve signup is offered only where a sign-in provider is too: signup
 * goes through a provider (epic #1396, decision 2 — production cannot send
 * verification mail), so the signup flag alone must not open a door with no
 * way through it. Any enabled registry provider is a way through (#1843).
 */
export function selfServeSignupEnabled(): boolean {
  try {
    return enabledSsoChoices().length > 0 && env().ERWEB_SELF_SERVE_SIGNUP_ENABLED;
  } catch {
    return false;
  }
}
