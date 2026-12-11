"use client";

import { useEffect, useRef } from "react";

import { Button } from "@/components/ui/button";
import { mountPrivacySettings } from "@/static/privacy-settings";

export function CookieSettings({ siteCounts = true }: { siteCounts?: boolean }) {
  const settings = useRef<HTMLFieldSetElement>(null);
  useEffect(() => {
    if (settings.current) return mountPrivacySettings(settings.current);
  }, [siteCounts]);

  return (
    <fieldset ref={settings} data-privacy-settings="" disabled className="grid max-w-xl gap-3">
      <legend className="mb-2 font-medium">Optional features on this browser</legend>
      <label className="flex min-h-11 items-center gap-3">
        <input type="checkbox" name="dataset" />
        Remember my last dataset in each workspace
      </label>
      <label className="flex min-h-11 items-center gap-3">
        <input type="checkbox" name="analytics" />
        Allow workspace interaction analytics
      </label>
      {siteCounts && (
        <label className="flex min-h-11 items-center gap-3">
          <input type="checkbox" name="pages" />
          Count visits to public pages
        </label>
      )}
      <div className="flex flex-wrap gap-3">
        <Button variant="outline" type="button" data-privacy-action="essential">
          Use necessary cookies only
        </Button>
        <Button variant="outline" type="button" data-privacy-action="save">
          Save my choices
        </Button>
      </div>
      <p role="status" className="text-sm" />
      <noscript>
        Optional features are off by default. Enable JavaScript to change a saved choice, or clear
        site cookies in your browser.
      </noscript>
    </fieldset>
  );
}
