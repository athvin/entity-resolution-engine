import type { Metadata } from "next";

import { ConnectionsContent } from "@/components/connections/connections-content";

export const metadata: Metadata = { title: "Connections" };

export default async function ConnectionsPage({ params }: { params: Promise<{ org: string }> }) {
  const { org } = await params;
  return <ConnectionsContent org={org} />;
}
