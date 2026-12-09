import { cookies } from "next/headers";
import { redirect } from "next/navigation";
import { connection } from "next/server";

import { WelcomeFlow } from "@/components/auth/front-door/welcome-flow";
import { joinableInvites } from "@/lib/auth/join";
import { PENDING_IDENTITY_COOKIE, readPendingIdentity } from "@/lib/auth/pending-identity";
import { selfServeSignupEnabled } from "@/lib/auth/signup-flags";
import { invitationScreen } from "@/lib/bff/invitations";
import { env } from "@/lib/env";

export const metadata = {
  title: "Set up your workspace",
  robots: { index: false },
  referrer: "no-referrer" as const,
};

/**
 * /welcome — a founder: a verified Google account with no invite and no
 * account, offered a workspace of their own (#1400; provisioning is #1402).
 * The five beats and their scene are #1403's `WelcomeFlow`.
 *
 * Guarded HERE, not only by the router that links to it, because a URL can be
 * typed: with signup off it does not exist, and anyone a pending invite is
 * waiting for is sent to /join — a member must never be offered "create a
 * workspace", or their company splits into a duplicate tenant.
 */
export default async function WelcomePage() {
  await connection();
  if (!env().ERWEB_DATABASE_URL.startsWith("pglite:")) {
    const state = await invitationScreen(true);
    if ("redirect" in state) redirect(state.redirect);
    return <WelcomeFlow email={state.email} name={state.name} />;
  }
  if (!selfServeSignupEnabled()) redirect("/login?error=sso_no_access");
  const identity = readPendingIdentity((await cookies()).get(PENDING_IDENTITY_COOKIE)?.value);
  if (!identity) redirect("/login?error=sso_state");
  const { live } = await joinableInvites({ email: identity.email, invite: null });
  if (live.length > 0) redirect("/join");

  return <WelcomeFlow email={identity.email} name={identity.name} />;
}
