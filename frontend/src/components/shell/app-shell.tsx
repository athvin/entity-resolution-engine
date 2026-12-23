"use client";

import { lazy, Suspense, useCallback, useEffect, useMemo, useState } from "react";

import { FirstRunOffer, useReportOnboarding } from "@/components/tour/first-run";
import { TourProvider } from "@/components/tour/tour-provider";
import type { Membership, SessionUser } from "@/lib/auth/types";
import { useOnboarding } from "@/lib/query/onboarding";
import { installInteractionListener } from "@/lib/telemetry/interaction";
import { tourForKind, tourRegistry } from "@/lib/tour/registry";
import type { TourProgress } from "@/lib/tour/types";
import { BottomTabs } from "./bottom-tabs";
import { ImpersonationBanner, type ImpersonationState } from "./impersonation-banner";
import { NavRail } from "./nav-rail";
import { TopBar } from "./top-bar";

const CommandPalette = lazy(async () => ({
  default: (await import("@/components/palette/command-palette")).CommandPalette,
}));

export interface ShellProps {
  org: string;
  user: SessionUser;
  memberships: Membership[];
  impersonation: ImpersonationState | null;
  /** First-run tours (#1405): whether the engine is mounted at all
   * (`ERWEB_TOURS_ENABLED`), and whether the test-fixture tour is offered. */
  tours?: { enabled: boolean; fixtures: boolean } | undefined;
  children: React.ReactNode;
}

export function AppShell({ org, user, memberships, impersonation, tours, children }: ShellProps) {
  // Mount on first use and preserve the search when the dialog is dismissed.
  const [paletteOpen, setPaletteOpen] = useState<boolean | null>(null);
  useEffect(() => {
    function togglePalette(event: KeyboardEvent) {
      if (event.key === "k" && (event.metaKey || event.ctrlKey)) {
        event.preventDefault();
        setPaletteOpen((open) => !open);
      }
    }
    document.addEventListener("keydown", togglePalette);
    return () => {
      document.removeEventListener("keydown", togglePalette);
    };
  }, []);
  const fixtureTours = tours?.fixtures ?? false;
  const registry = useMemo(() => tourRegistry({ fixtures: fixtureTours }), [fixtureTours]);
  // Tour progress is stored per user per workspace (#1404), and only for the
  // tour this workspace's first run offers: never while impersonating, and
  // never for a reader with no stored state, whose replays record nothing.
  const recordsProgress = Boolean(tours?.enabled) && impersonation === null;
  const onboarding = useOnboarding(org, recordsProgress);
  const report = useReportOnboarding(org);
  const kind = onboarding.data?.onboarding?.kind;
  const onProgress = useCallback(
    (progress: TourProgress) => {
      if (!recordsProgress || !kind || progress.tourId !== tourForKind(kind, registry)) return;
      report({
        kind,
        lastStep: progress.lastStep,
        ...(progress.event === "started" ? { started: true } : {}),
        ...(progress.event === "completed" ? { completed: true } : {}),
      });
    },
    [kind, recordsProgress, registry, report],
  );
  // One delegated click listener for the whole signed-in surface. Installed
  // here rather than per-component so nothing has to opt in, and returned as a
  // teardown so React strict mode's double-invoke does not leave two.
  useEffect(() => {
    const uninstall = installInteractionListener();
    return uninstall;
  }, []);
  const shell = (
    // `data-app-shell` is the hook `globals.css` keys the fixed-bar scroll
    // padding off — those bars exist only inside this shell.
    <div className="app-ground flex min-h-dvh flex-col" data-app-shell>
      {impersonation && <ImpersonationBanner impersonation={impersonation} />}
      <TopBar
        org={org}
        user={user}
        memberships={memberships}
        impersonating={impersonation !== null}
        onOpenPalette={() => {
          setPaletteOpen(true);
        }}
      />
      <div className="flex flex-1">
        <NavRail org={org} />
        <main className="min-w-0 flex-1 px-4 pt-4 pb-24 lg:px-8 lg:pb-8">{children}</main>
      </div>
      <BottomTabs org={org} />
      {tours?.enabled && <FirstRunOffer org={org} impersonating={impersonation !== null} />}
      {paletteOpen !== null && (
        <Suspense fallback={null}>
          <CommandPalette
            org={org}
            user={user}
            memberships={memberships}
            impersonating={impersonation !== null}
            open={paletteOpen}
            onOpenChange={setPaletteOpen}
          />
        </Suspense>
      )}
    </div>
  );
  // With tours off the shell is exactly what it was before the engine
  // existed: no provider, no overlay, no live region.
  if (!tours?.enabled) return shell;
  return (
    <TourProvider
      org={org}
      role={memberships.find((membership) => membership.org === org)?.role ?? null}
      tours={registry}
      onProgress={onProgress}
    >
      {shell}
    </TourProvider>
  );
}
