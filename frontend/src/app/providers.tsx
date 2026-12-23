"use client";

import { useEffect } from "react";
import {
  allowsDatasetMemory,
  browserCookies,
  clearRememberedDatasets,
} from "@/lib/site/privacy-choices";
import { usePathname } from "next/navigation";
import { ThemeProvider } from "next-themes";

import { MARKETING_PUBLIC_PATHS } from "@/lib/site/routes";

/** First path segments of the `(auth)` pages; `reset` and `invite` also carry a token. */
const ACCOUNT_PAGES: ReadonlySet<string> = new Set(["login", "reset", "invite", "join", "welcome"]);

/**
 * The root layout's only provider: the theme, which every page needs.
 *
 * Deliberately small. Everything the signed-in app needs (React Query, toasts,
 * BFF error handling) lives in `AppProviders`, mounted by the app's own
 * layouts, so the marketing site does not download it: before this split every
 * marketing page shipped ~247 KB gzip of JavaScript, mostly app machinery.
 */
export function Providers({ children }: { children: React.ReactNode }) {
  const pathname = usePathname();
  useEffect(() => {
    if (!allowsDatasetMemory(browserCookies())) clearRememberedDatasets();
  }, []);
  // The marketing site has no theme control, so it is always dark: a visitor's
  // stored choice from the app must not leave them in a theme they cannot leave.
  // The signed-out account pages follow from it, so they stay dark too rather
  // than flashing white. The stored choice applies again once signed in.
  const alwaysDark =
    MARKETING_PUBLIC_PATHS.includes(pathname) || ACCOUNT_PAGES.has(pathname.split("/")[1] ?? "");
  return (
    <ThemeProvider
      attribute="class"
      defaultTheme={alwaysDark ? "dark" : "system"}
      {...(alwaysDark ? { forcedTheme: "dark" } : {})}
      enableSystem
      disableTransitionOnChange
    >
      {children}
    </ThemeProvider>
  );
}
