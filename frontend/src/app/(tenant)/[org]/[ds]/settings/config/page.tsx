import type { Metadata } from "next";

import { ConfigStudio } from "@/components/config/config-studio";
import { LexiconEditor } from "@/components/config/lexicon-editor";
import { IgnoreWordsEditor } from "@/components/config/ignore-words-editor";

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
    <div className="flex flex-col gap-4">
      <ConfigStudio
        org={org}
        transformSource={one(query.transform_source)}
        transformAttribute={one(query.transform_attribute)}
      />
      <LexiconEditor org={org} />
      <IgnoreWordsEditor org={org} />
    </div>
  );
}
