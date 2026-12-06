"use client";

import { useEffect, useState } from "react";

import { Button } from "@/components/ui/button";
import {
  allowsAnalytics,
  allowsDatasetMemory,
  allowsPageCounts,
  browserCookies,
  savePrivacyChoices,
} from "@/lib/site/privacy-choices";

export function CookieSettings({ siteCounts = true }: { siteCounts?: boolean }) {
  const [dataset, setDataset] = useState(false);
  const [analytics, setAnalytics] = useState(false);
  const [pages, setPages] = useState(false);
  const [ready, setReady] = useState(false);
  const [status, setStatus] = useState("");

  useEffect(() => {
    const read = () => {
      const cookies = browserCookies();
      setDataset(allowsDatasetMemory(cookies));
      setAnalytics(allowsAnalytics(cookies));
      setPages(allowsPageCounts(cookies));
      setReady(true);
      setStatus("");
    };
    read();
    window.addEventListener("pageshow", read);
    window.addEventListener("focus", read);
    return () => {
      window.removeEventListener("pageshow", read);
      window.removeEventListener("focus", read);
    };
  }, []);

  function save(remember: boolean, measure: boolean, countPages: boolean) {
    const ok = savePrivacyChoices(remember, measure, countPages);
    setDataset(allowsDatasetMemory(browserCookies()));
    setAnalytics(allowsAnalytics(browserCookies()));
    setPages(allowsPageCounts(browserCookies()));
    setStatus(
      ok
        ? "Your choices have been saved in this browser."
        : "Your browser could not save that choice. Check your browser’s cookie settings.",
    );
  }

  return (
    <fieldset disabled={!ready} className="grid max-w-xl gap-3">
      <legend className="mb-2 font-medium">Optional features on this browser</legend>
      <label className="flex min-h-11 items-center gap-3">
        <input
          type="checkbox"
          checked={dataset}
          onChange={(event) => {
            setDataset(event.target.checked);
            setStatus("");
          }}
        />
        Remember my last dataset in each workspace
      </label>
      <label className="flex min-h-11 items-center gap-3">
        <input
          type="checkbox"
          checked={analytics}
          onChange={(event) => {
            setAnalytics(event.target.checked);
            setStatus("");
          }}
        />
        Allow workspace interaction analytics
      </label>
      {siteCounts && (
        <label className="flex min-h-11 items-center gap-3">
          <input
            type="checkbox"
            checked={pages}
            onChange={(event) => {
              setPages(event.target.checked);
              setStatus("");
            }}
          />
          Count visits to public pages
        </label>
      )}
      <div className="flex flex-wrap gap-3">
        <Button
          variant="outline"
          type="button"
          onClick={() => {
            save(false, false, false);
          }}
        >
          Use necessary cookies only
        </Button>
        <Button
          variant="outline"
          type="button"
          onClick={() => {
            save(dataset, analytics, pages);
          }}
        >
          Save my choices
        </Button>
      </div>
      <p role="status" className="text-sm">
        {status}
      </p>
      <noscript>
        Optional features are off by default. Enable JavaScript to change a saved choice, or clear
        site cookies in your browser.
      </noscript>
    </fieldset>
  );
}
