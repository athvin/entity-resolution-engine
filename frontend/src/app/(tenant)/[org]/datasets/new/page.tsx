import type { Metadata } from "next";

import { NewDatasetWizard } from "@/components/datasets/new-dataset-wizard";

export const metadata: Metadata = { title: "New dataset" };

export default async function NewDatasetPage({
  params,
  searchParams,
}: {
  params: Promise<{ org: string }>;
  searchParams: Promise<{ sample?: string | string[] }>;
}) {
  const { org } = await params;
  // `?sample=1` is the founder tour's (#1406): it suggests the sample dataset.
  const { sample } = await searchParams;
  return <NewDatasetWizard org={org} suggestSample={sample === "1"} />;
}
