import type { Metadata } from "next";

import ConfigStudioContent from "@/components/config/config-studio-content";

export const metadata: Metadata = { title: "Config studio" };

/** `?transform_source=…&transform_attribute=…` opens the transform builder on
 * that source and field (#1698) — the sources page's "try it" link. */
function one(value: string | string[] | undefined): string | undefined {
  return typeof value === "string" && value !== "" ? value : undefined;
}

export default async function ConfigPage({
  params,
  searchParams,
}: {
  params: Promise<{ org: string }>;
  searchParams: Promise<Record<string, string | string[] | undefined>>;
}) {
  const { org } = await params;
  const query = await searchParams;
  return (
    <ConfigStudioContent
      org={org}
      transformSource={one(query.transform_source)}
      transformAttribute={one(query.transform_attribute)}
    />
  );
}
