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
import { ACCOUNT_REQUEST_PATH, SUPPORT_CONTACT_PATH } from "@/lib/site/contacts";
import { bffFetch, BffRequestError } from "@/lib/api/client";
import { safeNextPath } from "@/lib/auth/redirect";

const NO_WORKSPACE_MESSAGE = "this account has no workspace yet — ask an admin for an invite";

/**
 * One sentence per `?error=` code, each naming the next action. The `sso_*`
 * codes are written by the SSO callback (#1399) and are the same for every
 * provider (#1843). The copy names the provider when exactly one is offered —
 * with Google alone, these are the sentences they always were — and is written
 * without one otherwise, since the code does not say which provider failed.
 * An unknown code shows nothing rather than echoing a parameter anyone can put
 * in a link.
 */
function errorCopy(provider: string | null): Record<string, string> {
  return {
    "no-workspace": NO_WORKSPACE_MESSAGE,
    sso_state: provider
      ? `that ${provider} sign-in expired or was interrupted — start again`
      : "that sign-in expired or was interrupted — start again",
    sso_unverified: provider
      ? `your ${provider} account's email isn't verified — verify it with ${provider}, then try again`
      : "that account's email isn't verified — verify it with the account's provider, then try again",
    sso_disabled: "this account is disabled — ask your admin to restore it",
    sso_unavailable: provider
      ? `${provider} sign-in isn't available right now — try again, or use your password`
      : "that sign-in isn't available right now — try again, or use your password",
    sso_no_access: provider
      ? `there's no workspace for this ${provider} account yet — ask your admin for an invite`
      : "there's no workspace for this account yet — ask your admin for an invite",
    sso_password_account: provider
      ? `this email has a password account — sign in with it, then link ${provider} in Settings → Profile`
      : "this email has a password account — sign in with it, then link this account in Settings → Profile",
    sso_invite_email: provider
      ? `that invitation is for a different email — continue with the ${provider} account it was sent to`
      : "that invitation is for a different email — continue with the account it was sent to",
  };
}

/** The `?error=` line, naming `provider` (a label) when one is given. */
export function errorFromParam(
  param: string | null,
  provider: string | null = null,
): string | null {
  const copy = errorCopy(provider);
  return param !== null && Object.hasOwn(copy, param) ? (copy[param] ?? null) : null;
}

/** The DupeZero logo, linking back to the marketing site. */
export function LoginLogo() {
  // The logo is a brand asset, not palette: its blue stays inside the image.
  // The link carries the title's old vertical padding (36px logo + 2×4px =
  // the 44px touch target), so the card's layout is unchanged.
  return (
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
  );
}

/**
 * The email-and-password form — the one form, used as it is by both login
 * cards: today's (no sign-in provider on) and the front door's disclosure (#1403).
 * `initialError` is the `?error=` line when this form is the card's only
 * content; `onSubmitting` lets a host clear a line it shows elsewhere.
 */
export function PasswordForm({
  initialError = null,
  onSubmitting,
  serverRedirect = false,
}: {
  initialError?: string | null;
  onSubmitting?: () => void;
  serverRedirect?: boolean;
}) {
  const searchParams = useSearchParams();
  const [error, setError] = useState<string | null>(initialError);
  const [pending, setPending] = useState(false);

  async function onSubmit(event: React.SyntheticEvent<HTMLFormElement, SubmitEvent>) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    setPending(true);
    setError(null);
    onSubmitting?.();
    const controller = new AbortController();
    const timeout = window.setTimeout(() => {
      controller.abort();
    }, 15_000);
    try {
      const result = await bffFetch("/api/auth/login", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          email: form.get("email"),
          password: form.get("password"),
          ...(serverRedirect ? { next: searchParams.get("next") } : {}),
        }),
        signal: controller.signal,
      });
      // A held tab falls back to the website's redirect handling on rollback.
      const target = result.returnPathChecked
        ? result.redirect
        : (safeNextPath(searchParams.get("next"), window.location.origin) ?? result.redirect);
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
  );
}

/**
 * The one line `?intent=signup` earns while self-serve sign-up is off (#1823).
 * /pricing's **Start free** links here, so without it a visitor who came to
 * make an account would meet a sign-in form and nothing saying why. Both
 * cards show it: this one (Google sign-in off, production until #1408) and
 * the front door's while signup is still off — #1408 turns Google sign-in on
 * a day before signup.
 */
export function SignupSoonNote() {
  return (
    <p className="text-muted-foreground text-center text-sm" data-testid="login-signup-soon">
      Self-serve sign-up opens soon.{" "}
      <Link href={ACCOUNT_REQUEST_PATH} className="text-brand-ink underline underline-offset-4">
        Ask us for an account
      </Link>{" "}
      and we&apos;ll set it up. Already have one? Sign in below.
    </p>
  );
}

/**
 * The sign-in card while no sign-in provider is on — the page as it has always
 * been. With any provider on, `/login` is the front door instead
 * (`front-door/login-door.tsx`), so production is unchanged until #1408.
 */
export function LoginForm({ serverRedirect = false }: { serverRedirect?: boolean }) {
  const searchParams = useSearchParams();
  const signupRequested = searchParams.get("intent") === "signup";
  return (
    <AuthFrame>
      <Card className="w-full max-w-sm" data-testid="login-card">
        <CardHeader className="space-y-2 text-center">
          <CardTitle className="flex justify-center">
            <LoginLogo />
          </CardTitle>
          <CardDescription>Sign in to your workspace</CardDescription>
        </CardHeader>
        <CardContent>
          {signupRequested && (
            <div className="mb-4">
              <SignupSoonNote />
            </div>
          )}
          <PasswordForm
            initialError={errorFromParam(searchParams.get("error"))}
            serverRedirect={serverRedirect}
          />
          <p className="text-muted-foreground mt-4 text-center text-sm">
            <Link href={SUPPORT_CONTACT_PATH} className="underline underline-offset-4">
              Contact support
            </Link>
          </p>
        </CardContent>
      </Card>
    </AuthFrame>
  );
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_174ed3adcc3a00c6: [
      `post /api/auth/login`,
      { ok: boolean; redirect: string; returnPathChecked?: boolean },
    ];
  }
}
