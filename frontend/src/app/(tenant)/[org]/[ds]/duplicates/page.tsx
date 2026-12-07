import type { Metadata } from "next";

import { DuplicatesContent } from "@/components/duplicates/duplicates-content";
import { memberFilterParam } from "@/lib/domain/group-filters";

export const metadata: Metadata = { title: "Duplicates" };

export default async function DuplicatesPage({
  params,
  searchParams,
}: {
  params: Promise<{ org: string }>;
  searchParams: Promise<{ member?: string | string[] }>;
}) {
  const { org } = await params;
  // `?member=<record key>` opens on that record's group, as if typed into the
  // filter bar: the member tour (#1407) links its largest group this way.
  const { member } = await searchParams;
  return <DuplicatesContent org={org} member={memberFilterParam(member)} />;
}
