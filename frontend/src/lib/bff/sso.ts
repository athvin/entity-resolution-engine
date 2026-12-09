import "server-only";
import { cookies } from "next/headers";
import { NextResponse } from "next/server";
import { z } from "zod";

import { SESSION_COOKIE } from "@/lib/auth/constants";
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
  provider: Pick<SsoProvider, "id">,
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

const callbackDecision = z.object({
  target: z.string(),
  sessionToken: z.string().min(1).optional(),
  sessionMaxAgeSeconds: z.number().int().positive().optional(),
  pendingIdentity: z.string().min(1).optional(),
});

export async function finishWithRust(
  provider: Pick<SsoProvider, "id">,
  query: URLSearchParams,
  cookie: string | undefined,
): Promise<z.output<typeof callbackDecision> | null> {
  const token = (await cookies()).get(SESSION_COOKIE)?.value;
  try {
    const response = await upstreamFetch({
      path: `/internal/web/sso/${provider.id}/callback`,
      method: "POST",
      authorization: token ? `Session ${token}` : null,
      json: { query: query.toString(), cookie: cookie ?? null },
    });
    if (response.status === 404) return null;
    if (response.ok) return callbackDecision.parse(await response.json());
  } catch {
    // A temporary account-service failure goes back to the login page.
  }
  return { target: "/login?error=sso_unavailable" };
}
