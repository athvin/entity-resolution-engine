"use client";

import { useState } from "react";
import Image from "next/image";
import Link from "next/link";
import { useSearchParams } from "next/navigation";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { AuthFrame } from "@/components/shell/auth-frame";
import { Label } from "@/components/ui/label";
import { bffFetch, BffRequestError } from "@/lib/api/client";
import { safeNextPath } from "@/lib/auth/redirect";

const NO_WORKSPACE_MESSAGE = "this account has no workspace yet — ask an admin for an invite";

/**
 * One sentence per `?error=` code, each naming the next action. The Google
 * codes are written by the SSO callback (#1399); an unknown code shows nothing
 * rather than echoing a parameter anyone can put in a link.
 */
const ERRORS: Record<string, string> = {
  "no-workspace": NO_WORKSPACE_MESSAGE,
  sso_state: "that Google sign-in expired or was interrupted — start again",
  sso_unverified:
    "your Google account's email isn't verified — verify it with Google, then try again",
  sso_disabled: "this account is disabled — ask your admin to restore it",
  sso_unavailable: "Google sign-in isn't available right now — try again, or use your password",
  sso_no_access: "there's no workspace for this Google account yet — ask your admin for an invite",
  sso_password_account:
    "this email has a password account — sign in with it, then link Google in Settings → Profile",
  sso_invite_email:
    "that invitation is for a different email — continue with the Google account it was sent to",
};

function errorFromParam(param: string | null): string | null {
  return param !== null && Object.hasOwn(ERRORS, param) ? (ERRORS[param] ?? null) : null;
}

/** The start route, carrying `next` through; the route sanitizes it. */
function googleStartHref(next: string | null): string {
  return next
    ? `/api/auth/sso/google/start?next=${encodeURIComponent(next)}`
    : "/api/auth/sso/google/start";
}

/**
 * The sign-in card. `google` is decided on the server (the flag and the client
 * configuration), so with Google sign-in off the button is not in the page at
 * all — not hidden, absent.
 */
export function LoginForm({ google }: { google: boolean }) {
  const searchParams = useSearchParams();
  const [error, setError] = useState<string | null>(() =>
    errorFromParam(searchParams.get("error")),
  );
  const [pending, setPending] = useState(false);

  async function onSubmit(event: React.SyntheticEvent<HTMLFormElement, SubmitEvent>) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    setPending(true);
    setError(null);
    const controller = new AbortController();
    const timeout = window.setTimeout(() => {
      controller.abort();
    }, 15_000);
    try {
      const result = await bffFetch<{ ok: boolean; redirect: string }>("/api/auth/login", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ email: form.get("email"), password: form.get("password") }),
        signal: controller.signal,
      });
      // `next` is attacker-controllable. Anything that is not a same-origin
      // path falls back to the redirect the BFF chose, which is ours.
      const target =
        safeNextPath(searchParams.get("next"), window.location.origin) ?? result.redirect;
      // A redirect back to /login means the session is live but there is
      // nowhere to land; pushing the same route would leave the spinner on.
      if (target.startsWith("/login")) {
        setError(
          errorFromParam(new URL(target, window.location.origin).searchParams.get("error")) ??
            NO_WORKSPACE_MESSAGE,
        );
        setPending(false);
        return;
      }
      // Cross the authentication boundary with a fresh document request. A
      // client-router transition can reuse signed-out state or stall, leaving
      // a valid session behind the disabled sign-in button.
      window.location.assign(target);
    } catch (cause) {
      setError(
        controller.signal.aborted
          ? "sign-in timed out — try again"
          : cause instanceof BffRequestError
            ? cause.message
            : "something went wrong — try again",
      );
      setPending(false);
    } finally {
      window.clearTimeout(timeout);
    }
  }

  return (
    <AuthFrame>
      <Card className="w-full max-w-sm" data-testid="login-card">
        <CardHeader className="space-y-2 text-center">
          {/* The logo is a brand asset, not palette: its blue stays inside the image.
              It links back to the marketing site. The link carries the title's old
              vertical padding (36px logo + 2×4px = the 44px touch target), so the
              card's layout is unchanged. */}
          <CardTitle className="flex justify-center">
            <Link
              href="/"
              aria-label="DupeZero home"
              className="focus-visible:ring-ring inline-flex min-h-11 items-center rounded-md px-1 focus-visible:ring-2 focus-visible:outline-none"
              data-testid="login-home-link"
            >
              <Image
                src="/brand/dupezero-logo-on-light.svg"
                alt="DupeZero"
                width={142}
                height={36}
                priority
                className="h-9 w-auto dark:hidden"
              />
              <Image
                src="/brand/dupezero-logo-on-dark.svg"
                alt="DupeZero"
                width={142}
                height={36}
                priority
                className="hidden h-9 w-auto dark:block"
              />
            </Link>
          </CardTitle>
          <CardDescription>Sign in to your workspace</CardDescription>
        </CardHeader>
        <CardContent>
          {google && (
            <div className="mb-4 grid gap-4">
              <Button asChild variant="outline" className="w-full" data-testid="login-google">
                <a href={googleStartHref(searchParams.get("next"))}>Continue with Google</a>
              </Button>
              <div
                className="text-muted-foreground flex items-center gap-3 text-xs"
                aria-hidden="true"
              >
                <span className="bg-border h-px flex-1" />
                or
                <span className="bg-border h-px flex-1" />
              </div>
            </div>
          )}
          <form method="post" onSubmit={(event) => void onSubmit(event)} className="grid gap-4">
            <div className="grid gap-2">
              <Label htmlFor="email">Email</Label>
              <Input
                id="email"
                name="email"
                type="email"
                autoComplete="email"
                placeholder="you@example.com"
                required
              />
            </div>
            <div className="grid gap-2">
              <Label htmlFor="password">Password</Label>
              <Input
                id="password"
                name="password"
                type="password"
                autoComplete="current-password"
                required
              />
            </div>
            {error && (
              <p className="text-negative text-sm" role="alert" data-testid="login-error">
                {error}
              </p>
            )}
            <Button type="submit" className="w-full" disabled={pending} data-testid="login-submit">
              {pending ? "Signing in…" : "Sign in"}
            </Button>
            <p className="text-muted-foreground text-center text-sm">
              <Link
                href="/reset"
                className="text-brand-ink underline underline-offset-4"
                data-testid="login-forgot"
              >
                Forgot your password?
              </Link>
            </p>
          </form>
        </CardContent>
      </Card>
    </AuthFrame>
  );
}
