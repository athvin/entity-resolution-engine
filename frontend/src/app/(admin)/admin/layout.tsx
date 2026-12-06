import { notFound, redirect } from "next/navigation";

import { AppProviders } from "@/app/app-providers";
import { AdminShell } from "@/components/admin/admin-shell";
import { identityFromCookies } from "@/lib/auth/session";
import { env } from "@/lib/env";

export default async function AdminLayout({ children }: { children: React.ReactNode }) {
  const identity = await identityFromCookies();
  if (!identity) redirect("/login?next=%2Fadmin%2Ftenants");
  // The console does not exist for non-operators.
  if (!identity.user.isSuperAdmin) notFound();
  // While impersonating, the super admin IS the tenant; exit first.
  if (identity.impersonating) redirect(`/${identity.impersonating.org}`);
  // A super admin by the staff rule (#1401) is told so: the grant is the
  // domain's, and lasts only as long as the Workspace account does.
  const staffDomain =
    identity.user.superAdminSource === "google_domain" ? env().ERWEB_STAFF_GOOGLE_DOMAIN : null;
  return (
    <AppProviders>
      <AdminShell user={identity.user} staffDomain={staffDomain}>
        {children}
      </AdminShell>
    </AppProviders>
  );
}
