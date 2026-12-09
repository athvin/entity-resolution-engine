import type { Metadata } from "next";
import { redirect } from "next/navigation";

import { DatasetDispatcher } from "@/components/datasets/dataset-dispatcher";
import { workspaceResume } from "@/lib/bff/signup";

export const metadata: Metadata = { title: "Workspace" };

/**
 * The workspace entry resumes a founder's setup when Rust reports unfinished
 * work. An established workspace uses the dataset dispatcher. See
 * [`DatasetDispatcher`] for the order it tries.
 */
export default async function OrgHome({ params }: { params: Promise<{ org: string }> }) {
  const { org } = await params;
  const resume = await workspaceResume(org);
  if (resume?.resume_on_entry)
    redirect(`/welcome?${new URLSearchParams({ org: resume.status.org })}`);
  return <DatasetDispatcher org={org} />;
}
