/// <reference types="vite/client" />
import type { ComponentPropsWithoutRef } from "react";

import darkLogo from "../public/brand/dupezero-logo-on-dark.svg?url";
import lightLogo from "../public/brand/dupezero-logo-on-light.svg?url";

const packagedImages: Record<string, string> = {
  "/brand/dupezero-logo-on-dark.svg": darkLogo,
  "/brand/dupezero-logo-on-light.svg": lightLogo,
};

export default function Image({
  src,
  priority,
  alt = "",
  ...image
}: ComponentPropsWithoutRef<"img"> & { src: string; priority?: boolean }) {
  return (
    // eslint-disable-next-line @next/next/no-img-element -- Vite provides the static asset URL.
    <img
      {...image}
      src={packagedImages[src] ?? src}
      alt={alt}
      fetchPriority={priority ? "high" : "auto"}
    />
  );
}
