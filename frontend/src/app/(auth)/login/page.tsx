import { Suspense } from "react";
import { connection } from "next/server";

import { FrontDoorFrame } from "@/components/auth/front-door/front-door-frame";
import { LoginDoorCard } from "@/components/auth/front-door/login-door";
import { LoginScene } from "@/components/auth/front-door/login-scene";
import { LoginForm } from "@/components/auth/login-form";
import { enabledSsoChoices } from "@/lib/auth/sso-config";
import { selfServeSignupEnabled } from "@/lib/auth/signup-flags";

export const metadata = {
  title: "Sign in",
  robots: { index: false },
  referrer: "no-referrer" as const,
};

/**
 * /login. A server component so the page is decided where the flags and the
 * client secrets live (#1399): no configuration crosses to the browser beyond
 * which card to draw, and each enabled provider's id and label (#1843).
 *
 * With a sign-in provider on, it is the front door (#1403): the Meridian scene
 * beside a card whose first action is "Continue with <provider>" — with Google
 * alone, "Continue with Google". With none on — production until #1408 — it is
 * exactly the page it has always been.
 *
 * `connection()` makes the page render per request: the flags are runtime
 * configuration, and a prerendered page would bake the build machine's answer.
 */
export default async function LoginPage() {
  await connection();
  const providers = enabledSsoChoices();
  if (providers.length === 0) {
    return (
      <Suspense>
        <LoginForm />
      </Suspense>
    );
  }
  return (
    <FrontDoorFrame door="login" stage={<LoginScene eyebrow="Meridian Supply · E-1042" />}>
      <Suspense>
        <LoginDoorCard signupEnabled={selfServeSignupEnabled()} providers={providers} />
      </Suspense>
    </FrontDoorFrame>
  );
}
