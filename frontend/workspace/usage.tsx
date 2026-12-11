import { lazy, Suspense, useEffect } from "react";
import { createRoot } from "react-dom/client";
import { useQuery, useQueryClient } from "@tanstack/react-query";

import { AppProviders } from "@/app/app-providers";
import { Providers } from "@/app/providers";
import { AppShell, type ShellProps } from "@/components/shell/app-shell";
import { DatasetGuard } from "@/components/shell/dataset-guard";
import { RecordUsageCard } from "@/components/settings/record-usage-card";
import { SettingsNav } from "@/components/settings/settings-nav";
import { bffFetch, BffRequestError } from "@/lib/api/client";
import { workspaceApiPrefix } from "@/lib/api/workspace-prefix";
import { memberFilterParam } from "@/lib/domain/group-filters";
import { useDataset } from "@/lib/query/datasets";
import { queryKeys } from "@/lib/query/keys";
import { type SessionInfo } from "@/lib/query/hooks";
import { useRecordUsage } from "@/lib/query/record-usage";
import { useSources } from "@/lib/query/sources";
import Link from "./link";
import "@/app/globals.css";

type Context = SessionInfo & { tours: NonNullable<ShellProps["tours"]> };

const loadDatasetList = () =>
  import("@/components/datasets/datasets-content").then(({ DatasetsContent }) => ({
    default: DatasetsContent,
  }));
const loadNewDataset = () =>
  import("@/components/datasets/new-dataset-wizard").then(({ NewDatasetWizard }) => ({
    default: NewDatasetWizard,
  }));
const loadDashboard = () =>
  import("@/components/dashboard/dashboard-content").then(({ DashboardContent }) => ({
    default: DashboardContent,
  }));
const loadSources = () => import("./sources");
const loadDuplicates = () =>
  import("@/components/duplicates/duplicates-content").then(({ DuplicatesContent }) => ({
    default: DuplicatesContent,
  }));
const loadRecords = () =>
  import("@/components/records/records-browser").then(({ RecordsBrowser }) => ({
    default: RecordsBrowser,
  }));
const loadEntity = () =>
  import("@/components/records/entity-view").then(({ EntityView }) => ({ default: EntityView }));
const loadConfigStudio = () => import("@/components/config/config-studio-content");
const DatasetList = lazy(loadDatasetList);
const NewDataset = lazy(loadNewDataset);
const Dashboard = lazy(loadDashboard);
const Sources = lazy(loadSources);
const Duplicates = lazy(loadDuplicates);
const Records = lazy(loadRecords);
const Entity = lazy(loadEntity);
const ConfigStudio = lazy(loadConfigStudio);

type WorkspacePage =
  | { kind: "usage" }
  | { kind: "datasets" }
  | { kind: "new-dataset"; suggestSample: boolean }
  | { kind: "dashboard"; ds: string }
  | { kind: "source"; ds: string; newSource: boolean }
  | { kind: "duplicates"; ds: string; member: string }
  | { kind: "records"; ds: string }
  | { kind: "entity"; ds: string; entityId: string }
  | {
      kind: "config";
      ds: string;
      transformSource: string | undefined;
      transformAttribute: string | undefined;
    };

function Workspace({ org, page }: { org: string; page: WorkspacePage }) {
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
  useRecordUsage(org, page.kind === "usage");
  const ds = "ds" in page ? page.ds : undefined;
  const dataset = useDataset(org, ds ?? "", ds !== undefined);
  useSources(org, ds ?? "", page.kind === "source" && dataset.data?.state === "active");
  useEffect(() => {
    if (context.error instanceof BffRequestError && context.error.status === 401) {
      const { pathname, search } = window.location;
      window.location.replace("/login?next=" + encodeURIComponent(pathname + search));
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
      <WorkspaceContent org={org} page={page} />
    </AppShell>
  );
}

function WorkspaceContent({ org, page }: { org: string; page: WorkspacePage }) {
  if (page.kind === "usage") {
    return (
      <div className="mx-auto flex w-full max-w-4xl min-w-0 flex-col gap-4">
        <SettingsNav org={org} />
        <RecordUsageCard org={org} />
      </div>
    );
  }
  if (page.kind === "datasets") {
    return (
      <Suspense fallback={<p role="status">Loading datasets…</p>}>
        <DatasetList org={org} />
      </Suspense>
    );
  }
  if (page.kind === "new-dataset") {
    return (
      <Suspense fallback={<p role="status">Loading dataset setup…</p>}>
        <NewDataset org={org} suggestSample={page.suggestSample} />
      </Suspense>
    );
  }
  if (page.kind === "dashboard") {
    return (
      <DatasetGuard org={org} ds={page.ds}>
        <Suspense fallback={<p role="status">Loading dashboard…</p>}>
          <Dashboard org={org} />
        </Suspense>
      </DatasetGuard>
    );
  }
  if (page.kind === "source") {
    return (
      <Suspense fallback={<p role="status">Loading sources…</p>}>
        <Sources org={org} ds={page.ds} newSource={page.newSource} />
      </Suspense>
    );
  }
  if (page.kind === "config") {
    return (
      <DatasetGuard org={org} ds={page.ds}>
        <div className="mx-auto flex w-full max-w-4xl min-w-0 flex-col gap-4">
          <SettingsNav org={org} />
          <Suspense fallback={<p role="status">Loading configuration…</p>}>
            <ConfigStudio
              org={org}
              transformSource={page.transformSource}
              transformAttribute={page.transformAttribute}
            />
          </Suspense>
        </div>
      </DatasetGuard>
    );
  }
  return (
    <DatasetGuard org={org} ds={page.ds}>
      <Suspense fallback={<p role="status">Loading results…</p>}>
        {page.kind === "duplicates" ? (
          <Duplicates org={org} member={page.member} />
        ) : page.kind === "entity" ? (
          <Entity org={org} entityId={page.entityId} />
        ) : (
          <Records org={org} />
        )}
      </Suspense>
    </DatasetGuard>
  );
}

function onlyValue(params: URLSearchParams, name: string): string | undefined {
  const values = params.getAll(name);
  return values.length === 1 && values[0] ? values[0] : undefined;
}

function workspacePage(section: string, route?: string, action?: string): WorkspacePage {
  if (section === "datasets") {
    if (route === "new") {
      document.title = "New dataset · DupeZero";
      void loadNewDataset().catch(() => undefined);
      const params = new URLSearchParams(window.location.search);
      return { kind: "new-dataset", suggestSample: onlyValue(params, "sample") === "1" };
    }
    document.title = "Datasets · DupeZero";
    void loadDatasetList().catch(() => undefined);
    return { kind: "datasets" };
  }
  switch (route) {
    case "dashboard":
      document.title = "Dashboard · DupeZero";
      void loadDashboard().catch(() => undefined);
      return { kind: "dashboard", ds: section };

    case "sources": {
      const newSource = action === "new";
      document.title = (newSource ? "New source" : "Sources") + " · DupeZero";
      void loadSources().catch(() => undefined);
      return { kind: "source", ds: section, newSource };
    }
    case "duplicates": {
      document.title = "Duplicates · DupeZero";
      void loadDuplicates().catch(() => undefined);
      const members = new URLSearchParams(window.location.search).getAll("member");
      const member = memberFilterParam(members.length === 1 ? members[0] : members);
      return { kind: "duplicates", ds: section, member };
    }
    case "records": {
      if (action) {
        document.title = "Entity · DupeZero";
        void loadEntity().catch(() => undefined);
        return { kind: "entity", ds: section, entityId: decodeURIComponent(action) };
      }
      document.title = "Records · DupeZero";
      void loadRecords().catch(() => undefined);
      return { kind: "records", ds: section };
    }
    case "settings": {
      if (action !== "config") return { kind: "usage" };
      document.title = "Config studio · DupeZero";
      void loadConfigStudio().catch(() => undefined);
      const params = new URLSearchParams(window.location.search);
      return {
        kind: "config",
        ds: section,
        transformSource: onlyValue(params, "transform_source"),
        transformAttribute: onlyValue(params, "transform_attribute"),
      };
    }
    default:
      return { kind: "usage" };
  }
}

const container = document.getElementById("app");
const [, org, section, route, action] = window.location.pathname.split("/");
if (container && org && section) {
  createRoot(container).render(
    <Providers>
      <AppProviders>
        <Workspace org={org} page={workspacePage(section, route, action)} />
      </AppProviders>
    </Providers>,
  );
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_6564ebc3c968e55a: [`/api/orgs/${string}/browser-context`, Context];
  }
}
