import { cookies } from "next/headers";
import { redirect } from "next/navigation";
import { connection } from "next/server";

import { JoinCard } from "@/components/auth/join-card";
import { joinableInvites } from "@/lib/auth/join";
import { PENDING_IDENTITY_COOKIE, readPendingIdentity } from "@/lib/auth/pending-identity";
import { selfServeSignupEnabled } from "@/lib/auth/signup-flags";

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
