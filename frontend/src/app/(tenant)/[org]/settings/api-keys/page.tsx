import type { Metadata } from "next";

import { ApiKeysContent } from "@/components/settings/api-keys-content";
import { datasetSlug, publicApiBase } from "@/lib/domain/public-api";
import { publicBaseUrl } from "@/lib/env";

export const metadata: Metadata = { title: "API keys" };

export default async function ApiKeysPage({
  params,
  searchParams,
}: {
  params: Promise<{ org: string }>;
  searchParams: Promise<{ ds?: string | string[] }>;
}) {
  const { org } = await params;
  // `?ds=` names the dataset the first call reads back (the founder tour's
  // step 7, #1406); without one it reads the organization.
  const { ds } = await searchParams;
  return (
    <ApiKeysContent org={org} apiBase={publicApiBase(publicBaseUrl())} dataset={datasetSlug(ds)} />
  );
}
