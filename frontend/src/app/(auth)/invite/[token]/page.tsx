import { connection } from "next/server";

import { AcceptInvite } from "@/components/auth/accept-invite";
import { googleSsoEnabled } from "@/lib/auth/google-sso";

export const metadata = {
  title: "Accept your invitation",
  robots: { index: false },
  referrer: "no-referrer" as const,
};

/**
 * /invite/[token]. A server component so "Continue with Google" is decided
 * where the flag lives (#1400); the accept form itself is client-side.
 */
export default async function AcceptInvitePage({ params }: { params: Promise<{ token: string }> }) {
  await connection();
  const { token } = await params;
  return <AcceptInvite token={token} google={googleSsoEnabled()} />;
}
