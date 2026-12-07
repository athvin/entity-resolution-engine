import type { Metadata } from "next";

import { PipelineContent } from "@/components/pipeline/pipeline-content";

export const metadata: Metadata = { title: "Pipeline" };

export default async function PipelinePage({ params }: { params: Promise<{ org: string }> }) {
  const { org } = await params;
  return <PipelineContent org={org} />;
}
