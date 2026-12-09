import type { Metadata } from "next";

import { NewSourceWizard } from "@/components/sources/new-source-wizard";

export const metadata: Metadata = { title: "New source" };

export default async function NewSourcePage({
  params,
}: {
  params: Promise<{ org: string; ds: string }>;
}) {
  const { org, ds } = await params;
  return <NewSourceWizard key={`${org}/${ds}`} org={org} ds={ds} />;
}
