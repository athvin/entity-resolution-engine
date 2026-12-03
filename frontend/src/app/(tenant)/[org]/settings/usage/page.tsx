import type { Metadata } from "next";

import { RecordUsageCard } from "@/components/settings/record-usage-card";

export const metadata: Metadata = { title: "Usage" };

export default async function UsageSettingsPage({ params }: { params: Promise<{ org: string }> }) {
  const { org } = await params;
  return <RecordUsageCard org={org} />;
}
