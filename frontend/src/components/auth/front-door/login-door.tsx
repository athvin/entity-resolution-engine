"use client";

import { useState } from "react";
import Link from "next/link";
import { useSearchParams } from "next/navigation";

import {
  errorFromParam,
  googleStartHref,
  LoginLogo,
  PasswordForm,
  SignupSoonNote,
} from "@/components/auth/login-form";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { PRICING_CONFIG } from "@/lib/pricing/config";
import { SUPPORT_CONTACT_PATH } from "@/lib/site/contacts";

/**
 * The front door's card (#1403), rendered only while Google sign-in is on.
 *
 * "Continue with Google" is the primary action. The email-and-password form
 * — the same `PasswordForm` today's card uses, not a fork — sits one press
 * away behind a native disclosure, which works before hydration and is
 * keyboard- and screen-reader-correct with no script. Its markup is identical
 * on the server and the client, so nothing in the card's flow is swapped at
 * hydration.
 *
 * `?intent=signup` (the way in from "Create your workspace" and /pricing's
 * **Start free**) changes the headline only while self-serve signup is on.
 * While it is off the card is the same sign-in card, with `SignupSoonNote`
 * above it so the visitor is told why (#1823). Each `?error=` code keeps its one line, shown above the
 * buttons so it is read before either is chosen.
 */
export function LoginDoorCard({ signupEnabled }: { signupEnabled: boolean }) {
  const searchParams = useSearchParams();
  const [paramError, setParamError] = useState(() => errorFromParam(searchParams.get("error")));
  const signupRequested = searchParams.get("intent") === "signup";
  const signup = signupEnabled && signupRequested;

  return (
    <Card className="w-full max-w-sm" data-testid="login-card">
      <CardHeader className="space-y-2 text-center">
        <CardTitle className="flex justify-center">
          <LoginLogo />
        </CardTitle>
        <h1 className="text-xl font-semibold tracking-tight" data-testid="login-headline">
          {signup ? "Create your workspace" : "Sign in to your workspace"}
        </h1>
        <CardDescription>
          {signup
            ? `Free for up to ${String(PRICING_CONFIG.FREE_PLAN_RECORDS)} records. Continue with Google to set it up.`
            : "Continue with the Google account your workspace knows you by."}
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-4">
        {signupRequested && !signupEnabled && <SignupSoonNote />}
        {paramError && (
          <p className="text-negative text-sm" role="alert" data-testid="login-error">
            {paramError}
          </p>
        )}
        <Button asChild className="w-full" data-testid="login-google">
          <a href={googleStartHref(searchParams.get("next"))}>Continue with Google</a>
        </Button>
        <details className="front-door-disclosure" data-testid="login-password">
          <summary data-testid="login-password-toggle">Use email and password</summary>
          <PasswordForm
            onSubmitting={() => {
              setParamError(null);
            }}
          />
        </details>
        <p className="text-muted-foreground text-center text-sm">
          <Link href={SUPPORT_CONTACT_PATH} className="underline underline-offset-4">
            Contact support
          </Link>
        </p>
      </CardContent>
    </Card>
  );
}
