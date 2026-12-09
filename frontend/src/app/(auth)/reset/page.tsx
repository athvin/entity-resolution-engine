import { connection } from "next/server";

import { RequestResetForm } from "@/components/auth/request-reset-form";
import { offeredProviders } from "@/lib/bff/sso";

export const metadata = {
  title: "Request a password reset",
  robots: { index: false },
  referrer: "no-referrer" as const,
};

/**
 * /reset — request a reset link. A server component so the "Signed up with
 * Google?" line appears only where Google sign-in is actually offered (#1398,
 * #1399): an account with no password gets no reset email, and the line is
 * where it learns why.
 */
export default async function RequestResetPage() {
  await connection();
  return (
    <RequestResetForm
      google={(await offeredProviders()).some((provider) => provider.id === "google")}
    />
  );
}
