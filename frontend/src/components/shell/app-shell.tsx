"use client";

import { useEffect, useMemo, useState } from "react";

import { CommandPalette } from "@/components/palette/command-palette";
import { TourProvider } from "@/components/tour/tour-provider";
import type { Membership, SessionUser } from "@/lib/auth/types";
import { installInteractionListener } from "@/lib/telemetry/interaction";
import { tourRegistry } from "@/lib/tour/registry";
import { BottomTabs } from "./bottom-tabs";
import { ImpersonationBanner, type ImpersonationState } from "./impersonation-banner";
import { NavRail } from "./nav-rail";
import { TopBar } from "./top-bar";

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
  const [paletteOpen, setPaletteOpen] = useState(false);
  const fixtureTours = tours?.fixtures ?? false;
  const registry = useMemo(() => tourRegistry({ fixtures: fixtureTours }), [fixtureTours]);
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
    <div className="flex min-h-dvh flex-col" data-app-shell>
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
      <CommandPalette
        org={org}
        user={user}
        memberships={memberships}
        impersonating={impersonation !== null}
        open={paletteOpen}
        onOpenChange={setPaletteOpen}
      />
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
    >
      {shell}
    </TourProvider>
  );
}
