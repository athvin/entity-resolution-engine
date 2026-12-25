"use client";

import Image from "next/image";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useTheme } from "next-themes";
import {
  Building2,
  ChevronsUpDown,
  CircleHelp,
  Layers,
  LifeBuoy,
  LogOut,
  Moon,
  Plus,
  Search,
  Settings2,
  ShieldCheck,
  Sun,
} from "lucide-react";

import { useTourReplay } from "@/components/tour/first-run";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { bffFetch } from "@/lib/api/client";
import { workspaceApiPrefix } from "@/lib/api/workspace-prefix";
import type { Membership, SessionUser } from "@/lib/auth/types";
import { useDatasets } from "@/lib/query/datasets";
import { SUPPORT_CONTACT_PATH } from "@/lib/site/contacts";
import { useDatasetSlug } from "@/lib/use-dataset-slug";

interface TopBarProps {
  org: string;
  user: SessionUser;
  memberships: Membership[];
  impersonating: boolean;
  onOpenPalette: () => void;
}

export function TopBar({ org, user, memberships, impersonating, onOpenPalette }: TopBarProps) {
  const router = useRouter();
  const { resolvedTheme, setTheme } = useTheme();
  const ds = useDatasetSlug();
  const datasets = useDatasets(org);
  // Help → Start tour (#1404): only where a tour can run here.
  const replayTour = useTourReplay(org, impersonating);

  async function signOut() {
    await bffFetch(`${workspaceApiPrefix}/auth/logout`, { method: "POST" });
    router.push("/login");
    router.refresh();
  }

  return (
    <header className="bg-background/95 sticky top-0 z-40 flex h-14 items-center gap-1 border-b px-2 backdrop-blur sm:gap-2 sm:px-4">
      {/* The product's own mark, in the corner above the menu. From lg it takes
          the rail's width, so the switchers start where the page does; on a
          phone it is the icon alone, which leaves them their room. */}
      <Link
        href={`/${org}/${ds}/dashboard`}
        aria-label="DupeZero, go to dashboard"
        className="focus-visible:ring-ring inline-flex h-11 min-w-11 shrink-0 items-center justify-center rounded-lg focus-visible:ring-2 focus-visible:outline-none sm:justify-start sm:px-2 lg:w-52.5"
        data-testid="app-logo"
      >
        <Image
          src="/brand/dupezero-icon-on-light.svg"
          alt=""
          width={28}
          height={28}
          className="size-7 sm:hidden dark:hidden"
        />
        <Image
          src="/brand/dupezero-icon-on-dark.svg"
          alt=""
          width={28}
          height={28}
          className="hidden size-7 max-sm:dark:block"
        />
        <Image
          src="/brand/dupezero-logo-on-light.svg"
          alt=""
          width={118}
          height={30}
          className="hidden h-7.5 w-auto sm:block dark:hidden"
        />
        <Image
          src="/brand/dupezero-logo-on-dark.svg"
          alt=""
          width={118}
          height={30}
          className="hidden h-7.5 w-auto sm:dark:block"
        />
      </Link>

      {/* Org switcher (or a plain label when the user belongs to just this org). */}
      {memberships.length > 1 ? (
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button
              variant="ghost"
              size="sm"
              className="min-w-11 gap-2 font-semibold max-[360px]:gap-1 max-[360px]:px-1 max-sm:h-11 max-sm:px-2"
              aria-label={`Switch workspace, ${org}`}
              data-testid="org-switcher"
            >
              <Building2 className="size-4 max-sm:hidden" />
              <span className="truncate">{org}</span>
              <ChevronsUpDown className="text-muted-foreground hidden size-3 sm:block" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="start">
            <DropdownMenuLabel>Switch workspace</DropdownMenuLabel>
            {memberships.map((membership) => (
              <DropdownMenuItem
                key={membership.org}
                onSelect={() => {
                  router.push(`/${membership.org}`);
                }}
              >
                <Building2 />
                {membership.org}
                <span className="text-muted-foreground ml-auto text-xs">{membership.role}</span>
              </DropdownMenuItem>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
      ) : (
        <span
          className="flex min-w-0 items-center gap-2 px-2 text-sm font-semibold"
          data-testid="org-label"
        >
          <Building2 className="size-4 max-sm:hidden" />
          <span className="truncate">{org}</span>
        </span>
      )}

      {/* Dataset switcher (or a plain label while the org has just one). */}
      {/* Always a menu, even at one dataset: its footer is the only route to
          the manage page and the create flow from inside a dataset, and an
          org with a single dataset is exactly the one that needs to find
          them. The org switcher stays conditional — you cannot create an org
          from here. */}
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            variant="ghost"
            size="sm"
            className="min-w-11 gap-2 font-medium max-[360px]:gap-1 max-[360px]:px-1 max-sm:h-11 max-sm:px-2"
            aria-label={`Switch dataset, ${ds}`}
            data-testid="dataset-switcher"
            data-tour="dataset-switcher"
          >
            <Layers className="size-4 max-sm:hidden" />
            <span className="truncate">{ds}</span>
            <ChevronsUpDown className="text-muted-foreground hidden size-3 sm:block" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start">
          <DropdownMenuLabel>Switch dataset</DropdownMenuLabel>
          {datasets.data?.map((dataset) => (
            <DropdownMenuItem
              key={dataset.name}
              onSelect={() => {
                router.push(`/${org}/${dataset.name}/dashboard`);
              }}
            >
              <Layers />
              {dataset.display_name ?? dataset.name}
              <span className="text-muted-foreground ml-auto text-[10px] tracking-wide uppercase">
                {dataset.entity_type}
              </span>
            </DropdownMenuItem>
          ))}
          <DropdownMenuSeparator />
          <DropdownMenuItem asChild data-testid="manage-datasets">
            <Link href={`/${org}/datasets`}>
              <Settings2 />
              Manage datasets
            </Link>
          </DropdownMenuItem>
          <DropdownMenuItem asChild data-testid="new-dataset-menu">
            <Link href={`/${org}/datasets/new`}>
              <Plus />
              New dataset
            </Link>
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>

      <div className="hidden flex-1 sm:block" />

      <Button
        variant="outline"
        size="sm"
        className="text-muted-foreground gap-2 max-sm:ml-auto max-sm:size-11 max-sm:shrink-0 lg:w-56 lg:justify-start"
        onClick={onOpenPalette}
        data-testid="open-palette"
        aria-label="Search and commands"
      >
        <Search className="size-4" />
        <span className="hidden lg:inline">Search or jump to…</span>
        <kbd className="bg-muted pointer-events-none ml-auto hidden rounded px-1.5 font-mono text-[10px] lg:inline">
          ⌘K
        </kbd>
      </Button>

      <Button
        variant="ghost"
        size="icon"
        className="shrink-0"
        aria-label="Toggle theme"
        onClick={() => {
          setTheme(resolvedTheme === "dark" ? "light" : "dark");
        }}
      >
        <Sun className="size-4 dark:hidden" />
        <Moon className="hidden size-4 dark:block" />
      </Button>

      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            variant="ghost"
            size="icon"
            className="shrink-0"
            aria-label="Account"
            data-testid="user-menu"
          >
            <span className="bg-primary text-primary-foreground flex size-7 items-center justify-center rounded-full text-xs font-semibold">
              {user.displayName.slice(0, 1).toUpperCase()}
            </span>
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          <DropdownMenuLabel>
            <div className="font-medium">{user.displayName}</div>
            <div className="text-muted-foreground text-xs font-normal">{user.email}</div>
          </DropdownMenuLabel>
          <DropdownMenuSeparator />
          {user.isSuperAdmin && !impersonating && (
            <DropdownMenuItem asChild data-testid="open-console">
              <Link href="/admin/tenants">
                <ShieldCheck />
                Operator console
              </Link>
            </DropdownMenuItem>
          )}
          {replayTour && (
            <>
              <DropdownMenuLabel className="text-muted-foreground text-xs font-normal">
                Help
              </DropdownMenuLabel>
              <DropdownMenuItem onSelect={replayTour} data-testid="start-tour-menu">
                <CircleHelp />
                Start tour
              </DropdownMenuItem>
              <DropdownMenuSeparator />
            </>
          )}
          <DropdownMenuItem asChild>
            <Link href="/legal/cookies">Cookies and privacy choices</Link>
          </DropdownMenuItem>
          <DropdownMenuItem asChild>
            <Link href={SUPPORT_CONTACT_PATH}>
              <LifeBuoy />
              Contact support
            </Link>
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={() => void signOut()} data-testid="sign-out">
            <LogOut />
            Sign out
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </header>
  );
}
