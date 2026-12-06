import { cookies } from "next/headers";
import { redirect } from "next/navigation";
import { connection } from "next/server";

import { AuthFrame } from "@/components/shell/auth-frame";
import { WelcomeForm } from "@/components/auth/welcome-form";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { joinableInvites } from "@/lib/auth/join";
import { PENDING_IDENTITY_COOKIE, readPendingIdentity } from "@/lib/auth/pending-identity";
import { selfServeSignupEnabled } from "@/lib/auth/signup-flags";

export const metadata = {
  title: "Set up your workspace",
  robots: { index: false },
  referrer: "no-referrer" as const,
};

/**
 * /welcome — a founder: a verified Google account with no invite and no
 * account, offered a workspace of their own (#1400; provisioning is #1402, the
 * scene is #1403).
 *
 * Guarded HERE, not only by the router that links to it, because a URL can be
 * typed: with signup off it does not exist, and anyone a pending invite is
 * waiting for is sent to /join — a member must never be offered "create a
 * workspace", or their company splits into a duplicate tenant.
 */
export default async function WelcomePage() {
  await connection();
  if (!selfServeSignupEnabled()) redirect("/login?error=sso_no_access");
  const identity = readPendingIdentity((await cookies()).get(PENDING_IDENTITY_COOKIE)?.value);
  if (!identity) redirect("/login?error=sso_state");
  const { live } = await joinableInvites({ email: identity.email, invite: null });
  if (live.length > 0) redirect("/join");

  return (
    <AuthFrame>
      <Card className="w-full max-w-sm" data-testid="welcome-card">
        <CardHeader className="space-y-2 text-center">
          <CardTitle className="text-2xl">Set up your workspace</CardTitle>
          <CardDescription data-testid="welcome-email">
            Free for up to 200 records. Signed in as {identity.email}.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <WelcomeForm email={identity.email} />
        </CardContent>
      </Card>
    </AuthFrame>
  );
}
