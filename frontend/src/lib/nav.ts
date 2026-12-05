import {
  Copy,
  GraduationCap,
  LineChart,
  Inbox,
  LayoutDashboard,
  Megaphone,
  Microscope,
  Play,
  Settings,
  Sparkles,
  Database,
  GitMerge,
  Users,
  Workflow,
  type LucideIcon,
} from "lucide-react";

/** The tenant IA (design doc §3.1). `milestone` marks screens that ship later —
 * they render visibly-pending rather than as dead links. */
/** The four jobs the app is used for, in the order a new customer meets them
 * once data is in: resolve it, look after where it comes from, tune the
 * matching, then use the result. The rail groups by these; the palette and the
 * phone's "More" menu read the same order. */
export const NAV_GROUPS = [
  { id: "resolve", label: "Resolve" },
  { id: "data", label: "Data" },
  { id: "tune", label: "Tune" },
  { id: "use", label: "Use" },
] as const;

export type NavGroupId = (typeof NAV_GROUPS)[number]["id"];

export interface NavItem {
  id: string;
  group: NavGroupId;
  label: string;
  icon: LucideIcon;
  path: (org: string, ds: string) => string;
  enabled: boolean;
  milestone?: string;
}

export const NAV_ITEMS: NavItem[] = [
  {
    id: "dashboard",
    group: "resolve",
    label: "Dashboard",
    icon: LayoutDashboard,
    path: (org, ds) => `/${org}/${ds}/dashboard`,
    enabled: true,
  },
  {
    id: "records",
    group: "resolve",
    label: "Records",
    icon: Users,
    path: (org, ds) => `/${org}/${ds}/records`,
    enabled: true,
  },
  {
    id: "duplicates",
    group: "resolve",
    label: "Duplicates",
    icon: Copy,
    path: (org, ds) => `/${org}/${ds}/duplicates`,
    enabled: true,
  },
  {
    id: "reviews",
    group: "resolve",
    label: "Reviews",
    icon: Inbox,
    path: (org, ds) => `/${org}/${ds}/reviews`,
    enabled: true,
  },
  {
    // First in Data: the whole of where this dataset's records come from and
    // where its results go (#1608). Sources, Runs and Writeback below are
    // each one part of it, in more detail.
    id: "pipeline",
    group: "data",
    label: "Pipeline",
    icon: Workflow,
    path: (org, ds) => `/${org}/${ds}/pipeline`,
    enabled: true,
  },
  {
    id: "sources",
    group: "data",
    label: "Sources",
    icon: Database,
    path: (org, ds) => `/${org}/${ds}/sources`,
    enabled: true,
  },
  {
    id: "runs",
    group: "data",
    label: "Runs",
    icon: Play,
    path: (org, ds) => `/${org}/${ds}/runs`,
    enabled: true,
  },
  {
    id: "writeback",
    group: "data",
    label: "Writeback",
    icon: GitMerge,
    path: (org, ds) => `/${org}/${ds}/writeback`,
    enabled: true,
  },
  {
    // In Data but not under Sources: Profile is what the data itself looks
    // like across the whole corpus. Filed under a single source it would be
    // invisible for the standardised and golden corpora, which have no source
    // to sit under.
    id: "profile",
    group: "data",
    label: "Profile",
    icon: Microscope,
    path: (org, ds) => `/${org}/${ds}/profile`,
    enabled: true,
  },
  {
    id: "labeling",
    group: "tune",
    label: "Labelling",
    icon: GraduationCap,
    path: (org, ds) => `/${org}/${ds}/labeling`,
    enabled: true,
  },
  {
    id: "insights",
    group: "tune",
    label: "Insights",
    icon: LineChart,
    path: (org, ds) => `/${org}/${ds}/insights`,
    enabled: true,
  },
  {
    id: "settings",
    group: "tune",
    label: "Settings",
    icon: Settings,
    path: (org, ds) => `/${org}/${ds}/settings`,
    enabled: true,
  },
  {
    id: "campaigns",
    group: "use",
    label: "Campaigns",
    icon: Megaphone,
    path: (org, ds) => `/${org}/${ds}/campaigns`,
    enabled: true,
  },
  {
    id: "assistant",
    group: "use",
    label: "Assistant",
    icon: Sparkles,
    path: (org, ds) => `/${org}/${ds}/assistant`,
    enabled: true,
  },
];

/** The four that fit a phone's bottom tab bar; the rest live in "More". */
export const MOBILE_TAB_IDS = ["dashboard", "records", "reviews", "runs"] as const;
