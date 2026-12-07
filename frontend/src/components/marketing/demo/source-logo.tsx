import type { SOURCE_NAMES } from "./story-model";

export type SourceName = (typeof SOURCE_NAMES)[number];

/** Text identifiers for the source illustration. Vendor names identify sources in the example. */
const SOURCES = {
  "Google Sheets": { badge: "GS", brand: "sheets" },
  Salesforce: { badge: "SF", brand: "salesforce" },
  SFTP: { badge: "FT", brand: undefined },
  "S3 files": { badge: "S3", brand: "s3" },
  Shopify: { badge: "SH", brand: "shopify" },
  "Custom API": { badge: "CA", brand: undefined },
  HubSpot: { badge: "HS", brand: "hubspot" },
  ZoomInfo: { badge: "ZI", brand: "zoominfo" },
} satisfies Record<SourceName, { badge: string; brand: string | undefined }>;

export function sourceBrand(name: SourceName): string | undefined {
  return SOURCES[name].brand;
}

export function SourceLogo({ name, size = 16 }: { name: SourceName; size?: number }) {
  return (
    <svg
      className="source-logo"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      aria-hidden="true"
      focusable="false"
    >
      <SourceGlyph name={name} x={12} y={12} size={18} />
    </svg>
  );
}

/** The same initials identify a record at each stage even when colour is unavailable. */
export function SourceGlyph({
  name,
  size,
  x = 0,
  y = 0,
}: {
  name: SourceName;
  size: number;
  x?: number;
  y?: number;
}) {
  return (
    <text
      x={x}
      y={y}
      textAnchor="middle"
      dominantBaseline="central"
      fontSize={size * 0.8}
      fontWeight={600}
      letterSpacing="-0.02em"
      fill="currentColor"
      data-glyph={name}
    >
      {SOURCES[name].badge}
    </text>
  );
}
