import { lazy, Suspense, useEffect } from "react";
import { createRoot } from "react-dom/client";
import { useQuery, useQueryClient } from "@tanstack/react-query";

import { AppProviders } from "@/app/app-providers";
import { Providers } from "@/app/providers";
import { AppShell, type ShellProps } from "@/components/shell/app-shell";
import { RecordUsageCard } from "@/components/settings/record-usage-card";
import { SettingsNav } from "@/components/settings/settings-nav";
import { bffFetch, BffRequestError } from "@/lib/api/client";
import { workspaceApiPrefix } from "@/lib/api/workspace-prefix";
import { useDataset } from "@/lib/query/datasets";
import { queryKeys } from "@/lib/query/keys";
import { type SessionInfo } from "@/lib/query/hooks";
import { useRecordUsage } from "@/lib/query/record-usage";
import { useSources } from "@/lib/query/sources";
import Link from "./link";
import "@/app/globals.css";

type Context = SessionInfo & { tours: NonNullable<ShellProps["tours"]> };

const loadSources = () => import("./sources");
const Sources = lazy(loadSources);

function Workspace({
  org,
  ds,
  newSource,
}: {
  org: string;
  ds: string | undefined;
  newSource: boolean;
}) {
  const client = useQueryClient();
  const context = useQuery({
    queryKey: [...queryKeys.org(org), "browser-context"],
    queryFn: async () => {
      const result = await bffFetch(
        `${workspaceApiPrefix}/orgs/${encodeURIComponent(org)}/browser-context`,
      );
      client.setQueryData(queryKeys.session(), result);
      return result;
    },
  });
  // Each page consumes the same cache entries as the shell's initial reads.
  useRecordUsage(org, ds === undefined);
  const dataset = useDataset(org, ds ?? "", ds !== undefined);
  useSources(org, ds ?? "", dataset.data?.state === "active");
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
      {ds === undefined ? (
        <div className="mx-auto flex w-full max-w-4xl min-w-0 flex-col gap-4">
          <SettingsNav org={org} />
          <RecordUsageCard org={org} />
        </div>
      ) : (
        <Suspense fallback={<p role="status">Loading sources…</p>}>
          <Sources org={org} ds={ds} newSource={newSource} />
        </Suspense>
      )}
    </AppShell>
  );
}

const container = document.getElementById("app");
const [, org, section, route, action] = window.location.pathname.split("/");
const ds = route === "sources" ? section : undefined;
const newSource = ds !== undefined && action === "new";
if (ds !== undefined) {
  document.title = (newSource ? "New source" : "Sources") + " · DupeZero";
  void loadSources().catch(() => undefined);
}
if (container && org) {
  createRoot(container).render(
    <Providers>
      <AppProviders>
        <Workspace org={org} ds={ds} newSource={newSource} />
      </AppProviders>
    </Providers>,
  );
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_6564ebc3c968e55a: [`/api/orgs/${string}/browser-context`, Context];
  }
}
