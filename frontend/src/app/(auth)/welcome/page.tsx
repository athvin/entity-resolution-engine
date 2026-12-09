import { cookies } from "next/headers";
import { redirect } from "next/navigation";
import { connection } from "next/server";

import { WelcomeFlow } from "@/components/auth/front-door/welcome-flow";
import { joinableInvites } from "@/lib/auth/join";
import { PENDING_IDENTITY_COOKIE, readPendingIdentity } from "@/lib/auth/pending-identity";
import { selfServeSignupEnabled } from "@/lib/auth/signup-flags";
import { invitationScreen } from "@/lib/bff/invitations";
import { workspaceResume } from "@/lib/bff/signup";
import { WELCOME_START } from "@/lib/domain/welcome-beats";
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
 * Rust authorizes recovery for an existing workspace. New workspace signup
 * requires the signup flag and a verified identity that has no pending invite.
 */
export default async function WelcomePage({
  searchParams,
}: {
  searchParams: Promise<{ org?: string | string[] }>;
}) {
  await connection();
  const { org } = await searchParams;
  const resume = typeof org === "string" ? await workspaceResume(org) : null;
  if (resume) {
    const { status } = resume;
    return (
      <WelcomeFlow
        email={resume.email}
        name={resume.person_name}
        initial={{
          ...WELCOME_START,
          beat: status.phase === "active" && !status.failed ? "ready" : "provisioning",
          kind: resume.entity_type,
          name: resume.workspace_name,
          org: status.org,
          phase: status.phase,
          failed: status.failed,
        }}
      />
    );
  }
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
