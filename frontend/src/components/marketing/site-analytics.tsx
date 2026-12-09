"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";

import { Button } from "@/components/ui/button";
import { ANALYTICS_HEADER } from "@/lib/site/analytics";
import {
  allowsAnalytics,
  allowsDatasetMemory,
  allowsPageCounts,
  browserCookies,
  PRIVACY_CHANGED,
  savedChoice,
  savePrivacyChoices,
} from "@/lib/site/privacy-choices";
import { MARKETING_PATHS } from "@/lib/site/routes";

function subscribe(update: () => void) {
  window.addEventListener(PRIVACY_CHANGED, update);
  window.addEventListener("focus", update);
  window.addEventListener("pageshow", update);
  return () => {
    window.removeEventListener(PRIVACY_CHANGED, update);
    window.removeEventListener("focus", update);
    window.removeEventListener("pageshow", update);
  };
}

const readChoice = () => savedChoice(browserCookies());
const initialChoice = () => "";

export function SiteAnalytics() {
  const path = usePathname();
  const choice = useSyncExternalStore(subscribe, readChoice, initialChoice);
  const recorded = useRef<string | null>(null);
  const [storageError, setStorageError] = useState(false);
  useEffect(() => {
    if (!choice || !allowsPageCounts(browserCookies()) || !MARKETING_PATHS.includes(path)) {
      recorded.current = null;
      return;
    }
    if (recorded.current === path) return;
    recorded.current = path;
    void fetch("/api/site-analytics", {
      method: "POST",
      headers: { [ANALYTICS_HEADER]: path },
      referrerPolicy: "no-referrer",
      keepalive: true,
    }).catch(() => undefined);
  }, [choice, path]);

  if (choice || path === "/legal/cookies") return null;
  function save(allow: boolean) {
    const cookie = browserCookies();
    setStorageError(
      !savePrivacyChoices(allowsDatasetMemory(cookie), allowsAnalytics(cookie), allow),
    );
  }

  return (
    <section aria-label="Website analytics preferences" className="bg-card border-b">
      <div className="mx-auto flex max-w-7xl flex-wrap items-center gap-x-6 gap-y-2 px-4 py-3 sm:px-6">
        <p className="flex-1 basis-72 text-sm">
          May we count which public pages people visit? A cookie remembers your choice.{" "}
          <Link href="/legal/cookies#choices" className="underline underline-offset-4">
            Cookie settings
          </Link>
        </p>
        <div className="flex flex-wrap gap-2">
          <Button
            className="min-h-11"
            variant="outline"
            data-page-count-choice="allow"
            onClick={() => {
              save(true);
            }}
          >
            Allow page counts
          </Button>
          <Button
            className="min-h-11"
            variant="outline"
            data-page-count-choice="decline"
            onClick={() => {
              save(false);
            }}
          >
            Decline page counts
          </Button>
        </div>
        {storageError && <p role="status">Your browser could not save this choice.</p>}
      </div>
    </section>
  );
}
