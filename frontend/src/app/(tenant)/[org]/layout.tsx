import { notFound, redirect } from "next/navigation";

import { AppProviders } from "@/app/app-providers";
import { AppShell } from "@/components/shell/app-shell";
import { identityFromCookies } from "@/lib/auth/session";
import { env } from "@/lib/env";

export default async function OrgLayout({
  children,
  params,
}: {
  children: React.ReactNode;
  params: Promise<{ org: string }>;
}) {
  const { org } = await params;
  const identity = await identityFromCookies();
  if (!identity) redirect(`/login?next=${encodeURIComponent(`/${org}`)}`);

  // An active impersonation pins the whole app to that tenant.
  if (identity.impersonating && identity.impersonating.org !== org) {
    redirect(`/${identity.impersonating.org}`);
  }
  const membership = identity.memberships.find((m) => m.org === org);
  // Non-members learn nothing about which orgs exist; super admins pass.
  if (!membership && !identity.user.isSuperAdmin) notFound();

  const impersonation = identity.impersonating
    ? {
        org: identity.impersonating.org,
        role: identity.impersonating.role,
        expiresAt: identity.impersonating.expiresAt.toISOString(),
      }
    : null;
  // While impersonating, the switcher shows exactly what the tenant would see.
  const memberships = impersonation
    ? [{ org: impersonation.org, role: impersonation.role }]
    : identity.memberships;

  // Tours (#1405) are read here, on the server, because the flag must never
  // reach the browser as configuration; the shell gets a plain answer. The
  // throwaway engine-check tour exists only beside the test fixtures.
  const tours = {
    enabled: env().ERWEB_TOURS_ENABLED,
    fixtures: process.env.ERWEB_TEST_FIXTURES === "1",
  };

  return (
    <AppProviders>
      <AppShell
        org={org}
        user={identity.user}
        memberships={memberships}
        impersonation={impersonation}
        tours={tours}
      >
        {children}
      </AppShell>
    </AppProviders>
  );
}
