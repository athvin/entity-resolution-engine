"use client";

import { Suspense, useState } from "react";
import Image from "next/image";
import Link from "next/link";
import { useSearchParams } from "next/navigation";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { AuthFrame } from "@/components/shell/auth-frame";
import { Label } from "@/components/ui/label";
import { SUPPORT_CONTACT_PATH } from "@/lib/site/contacts";
import { bffFetch, BffRequestError } from "@/lib/api/client";
import { safeNextPath } from "@/lib/auth/redirect";

const NO_WORKSPACE_MESSAGE = "this account has no workspace yet — ask an admin for an invite";

function errorFromParam(param: string | null): string | null {
  return param === "no-workspace" ? NO_WORKSPACE_MESSAGE : null;
}

function LoginForm() {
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
          <form onSubmit={(event) => void onSubmit(event)} className="grid gap-4">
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

export default function LoginPage() {
  return (
    <Suspense>
      <LoginForm />
    </Suspense>
  );
}
