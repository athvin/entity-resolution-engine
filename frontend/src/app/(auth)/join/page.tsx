import { cookies } from "next/headers";
import { redirect } from "next/navigation";
import { connection } from "next/server";

import { JoinCard } from "@/components/auth/join-card";
import { joinableInvites } from "@/lib/auth/join";
import { PENDING_IDENTITY_COOKIE, readPendingIdentity } from "@/lib/auth/pending-identity";
import { selfServeSignupEnabled } from "@/lib/auth/signup-flags";
import { invitationScreen } from "@/lib/bff/invitations";
import { env } from "@/lib/env";

export const metadata = {
  title: "Join a workspace",
  robots: { index: false },
  referrer: "no-referrer" as const,
};

/**
 * /join — a Google account joining workspaces that invited its email (#1400).
 *
 * Reached only from the Google callback, which holds the verified claims in
 * the pending-identity cookie. Nothing has been created yet: the user, the
 * identity and the memberships are written when the person presses Join. This
 * ticket builds it functionally; #1403 makes it cinematic.
 */
export default async function JoinPage() {
  await connection();
  if (!env().ERWEB_DATABASE_URL.startsWith("pglite:")) {
    const state = await invitationScreen(false);
    if ("redirect" in state) redirect(state.redirect);
    return (
      <JoinCard
        email={state.email}
        live={state.live}
        expired={state.expired}
        canFound={state.can_found}
      />
    );
  }
  const identity = readPendingIdentity((await cookies()).get(PENDING_IDENTITY_COOKIE)?.value);
  if (!identity) redirect("/login?error=sso_state");
  const { live, expired } = await joinableInvites(identity);
  return (
    <JoinCard
      email={identity.email}
      live={live}
      expired={expired}
      canFound={selfServeSignupEnabled()}
    />
  );
}
