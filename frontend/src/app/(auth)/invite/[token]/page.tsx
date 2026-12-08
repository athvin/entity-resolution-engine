import { connection } from "next/server";

import { AcceptInvite } from "@/components/auth/accept-invite";
import { enabledSsoChoices } from "@/lib/auth/sso-config";

export const metadata = {
  title: "Accept your invitation",
  robots: { index: false },
  referrer: "no-referrer" as const,
};

/**
 * /invite/[token]. A server component so each "Continue with <provider>" is
 * decided where the flags live (#1400, #1843); the accept form itself is
 * client-side.
 */
export default async function AcceptInvitePage({ params }: { params: Promise<{ token: string }> }) {
  await connection();
  const { token } = await params;
  return <AcceptInvite token={token} providers={enabledSsoChoices()} />;
}
