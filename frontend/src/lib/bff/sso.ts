import "server-only";
import { cookies } from "next/headers";
import { NextResponse } from "next/server";
import { z } from "zod";

import { SESSION_COOKIE } from "@/lib/auth/constants";
import type { SsoOutcome } from "@/lib/auth/oidc-sso";
import { enabledSsoChoices } from "@/lib/auth/sso-config";
import type { SsoProvider } from "@/lib/auth/sso-providers";
import type { SsoChoice } from "@/lib/domain/sso";
import { notFound, redirectWithinApp, setAttemptCookie } from "@/lib/auth/sso-response";
import { env } from "@/lib/env";
import { upstreamFetch } from "./upstream";

export function usesFixtureProvider(): boolean {
  return env().ERWEB_DATABASE_URL.startsWith("pglite:");
}

const choices = z.array(z.object({ id: z.string(), label: z.string() }));

export async function offeredProviders(): Promise<SsoChoice[]> {
  if (usesFixtureProvider()) return enabledSsoChoices();
  try {
    const response = await upstreamFetch({
      path: "/internal/web/sso/providers",
      authorization: null,
    });
    return response.ok ? choices.parse(await response.json()) : [];
  } catch {
    // The password form is still useful when provider discovery is unavailable.
    return [];
  }
}

const begun = z.discriminatedUnion("status", [
  z.object({ status: z.literal(302), location: z.url(), attempt: z.string().min(1) }),
  z.object({ status: z.literal(303), location: z.string() }),
]);

export async function startWithRust(
  provider: SsoProvider,
  query: URLSearchParams,
): Promise<NextResponse> {
  const token = (await cookies()).get(SESSION_COOKIE)?.value;
  try {
    const response = await upstreamFetch({
      path: `/internal/web/sso/${provider.id}/start`,
      method: "POST",
      authorization: token ? `Session ${token}` : null,
      json: { next: query.get("next"), invite: query.get("invite"), intent: query.get("intent") },
    });
    if (response.status === 404) return notFound();
    if (response.ok) {
      const decision = begun.parse(await response.json());
      if (decision.status === 303) return redirectWithinApp(decision.location);
      const redirect = NextResponse.redirect(decision.location, 302);
      setAttemptCookie(redirect, provider, decision.attempt);
      return redirect;
    }
  } catch {
    // The login page already explains a temporarily unavailable provider.
  }
  return redirectWithinApp("/login?error=sso_unavailable");
}

/** Only the private account handler sees the verified claims while first-sign-in decisions migrate. */
export async function verifyWithRust(
  provider: SsoProvider,
  query: URLSearchParams,
  cookie: string | undefined,
): Promise<SsoOutcome | null> {
  try {
    const response = await upstreamFetch({
      path: `/internal/web/sso/${provider.id}/verify`,
      method: "POST",
      authorization: null,
      json: { query: query.toString(), cookie: cookie ?? null },
    });
    if (response.status === 404) return null;
    if (response.ok) return (await response.json()) as SsoOutcome;
  } catch {
    // Never include provider responses or attempts in a diagnostic.
  }
  return { ok: false, code: "sso_unavailable", reason: "idp_unreachable", pending: null };
}
