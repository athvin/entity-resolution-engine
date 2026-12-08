import { useEffect } from "react";
import { createRoot } from "react-dom/client";
import { useQuery, useQueryClient } from "@tanstack/react-query";

import { AppProviders } from "@/app/app-providers";
import { Providers } from "@/app/providers";
import { AppShell, type ShellProps } from "@/components/shell/app-shell";
import { RecordUsageCard } from "@/components/settings/record-usage-card";
import { SettingsNav } from "@/components/settings/settings-nav";
import { bffFetch, BffRequestError } from "@/lib/api/client";
import { workspaceApiPrefix } from "@/lib/api/workspace-prefix";
import { queryKeys } from "@/lib/query/keys";
import { type SessionInfo } from "@/lib/query/hooks";
import { useRecordUsage } from "@/lib/query/record-usage";
import Link from "./link";
import "@/app/globals.css";

type Context = SessionInfo & { tours: NonNullable<ShellProps["tours"]> };

function Usage({ org }: { org: string }) {
  const client = useQueryClient();
  const context = useQuery({
    queryKey: [...queryKeys.org(org), "browser-context"],
    queryFn: async () => {
      const result = await bffFetch<Context>(
        `${workspaceApiPrefix}/orgs/${encodeURIComponent(org)}/browser-context`,
      );
      client.setQueryData(queryKeys.session(), result);
      return result;
    },
  });
  // Begin the allowance read alongside the shell. The card reuses the same query.
  useRecordUsage(org);
  useEffect(() => {
    if (context.error instanceof BffRequestError && context.error.status === 401) {
      window.location.replace("/login?next=" + encodeURIComponent(window.location.pathname));
    }
  }, [context.error]);
  if (context.isPending) return <p role="status">Loading workspace…</p>;
  if (context.isError) {
    return (
      <main role="alert">
        Unable to open this workspace. <Link href="/login">Sign in again</Link>
      </main>
    );
  }
  const { user, memberships, impersonating, tours } = context.data;
  return (
    <AppShell
      org={org}
      user={user}
      memberships={impersonating ? [impersonating] : memberships}
      impersonation={impersonating}
      tours={tours}
    >
      <div className="mx-auto flex w-full max-w-4xl min-w-0 flex-col gap-4">
        <SettingsNav org={org} />
        <RecordUsageCard org={org} />
      </div>
    </AppShell>
  );
}

const container = document.getElementById("app");
const org = window.location.pathname.split("/")[1];
if (container && org) {
  createRoot(container).render(
    <Providers>
      <AppProviders>
        <Usage org={org} />
      </AppProviders>
    </Providers>,
  );
}
