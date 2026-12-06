import { Suspense } from "react";
import { connection } from "next/server";

import { LoginForm } from "@/components/auth/login-form";
import { googleSsoEnabled } from "@/lib/auth/google-sso";

export const metadata = {
  title: "Sign in",
  robots: { index: false },
  referrer: "no-referrer" as const,
};

/**
 * /login. A server component only so the Google button is decided where the
 * flag and the client secret live (#1399): the form itself is client-side, and
 * no configuration crosses to the browser beyond "show the button or not".
 *
 * `connection()` makes the page render per request: the flag is runtime
 * configuration, and a prerendered page would bake the build machine's answer.
 */
export default async function LoginPage() {
  await connection();
  return (
    <Suspense>
      <LoginForm google={googleSsoEnabled()} />
    </Suspense>
  );
}
