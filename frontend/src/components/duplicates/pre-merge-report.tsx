"use client";

import { useState } from "react";
import { Download } from "lucide-react";

import { Button } from "@/components/ui/button";
import { useToast } from "@/components/ui/toaster";
import {
  DEFAULT_MASTER_ELECTION_POLICY,
  MASTER_ELECTION_POLICIES,
  POLICY_COPY,
  policyLabel,
  type MasterElectionPolicy,
} from "@/lib/domain/master-election";

import { useDatasetSlug } from "@/lib/use-dataset-slug";
/**
 * The pre-merge report: what would merge, and which record survives as master.
 *
 * The master-election policy is the whole reason this is a control rather than a
 * plain download link. Five policies elect five different survivors from the
 * same lake, and nothing in the output says which one produced it — so the
 * choice is made here, explained in the steward's terms, and carried into the
 * filename.
 *
 * Read-only by construction: electing a master for a report neither writes to
 * the lake nor costs a rebuild, which is why viewers may run it and why the
 * policy does not live in the config studio.
 */
export function PreMergeReport({ org }: { org: string }) {
  const ds = useDatasetSlug();
  const [policy, setPolicy] = useState<MasterElectionPolicy>(DEFAULT_MASTER_ELECTION_POLICY);
  const [pending, setPending] = useState(false);
  const toast = useToast();

  async function download() {
    setPending(true);
    try {
      const response = await fetch(
        `/api/orgs/${org}/datasets/${ds}/merge-plans?policy=${policy}&format=csv`,
        {
          cache: "no-store",
        },
      );
      if (!response.ok) throw new Error(`export failed (${String(response.status)})`);
      const blob = await response.blob();
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement("a");
      anchor.href = url;
      anchor.download = `pre-merge-${org}-${policy}.csv`;
      anchor.click();
      URL.revokeObjectURL(url);
      toast({ title: "Pre-merge report downloaded", description: POLICY_COPY[policy] });
    } catch (error) {
      toast({
        title: "Could not build the report",
        description: error instanceof Error ? error.message : "unknown error",
        tone: "destructive",
      });
    } finally {
      setPending(false);
    }
  }

  return (
    <section
      data-testid="pre-merge-report"
      className="flex flex-col gap-3 p-4 lg:flex-row lg:items-end lg:gap-8 lg:px-6"
    >
      <div className="flex flex-1 flex-col gap-1">
        <h2 className="text-sm font-semibold">Pre-merge report</h2>
        <p className="text-muted-foreground text-sm">
          Every group that would merge, the record it keeps, and the values that survive.
        </p>
        <p className="text-muted-foreground text-xs" data-testid="master-policy-copy">
          Master = {POLICY_COPY[policy]}. This changes the report only.
        </p>
      </div>
      <div className="flex flex-wrap items-end gap-2">
        <label className="flex flex-col gap-1 text-sm">
          <span className="text-muted-foreground text-xs">Keep as master</span>
          <select
            value={policy}
            onChange={(event) => {
              setPolicy(event.target.value as MasterElectionPolicy);
            }}
            className="border-input bg-background h-9 rounded-md border px-2 text-sm"
            data-testid="master-policy"
          >
            {MASTER_ELECTION_POLICIES.map((entry) => (
              <option key={entry} value={entry}>
                {policyLabel(entry)}
              </option>
            ))}
          </select>
        </label>
        <Button
          variant="outline"
          onClick={() => {
            void download();
          }}
          disabled={pending}
          className="h-9"
          data-testid="download-pre-merge"
        >
          <Download className="size-4" />
          {pending ? "Building…" : "Download CSV"}
        </Button>
      </div>
    </section>
  );
}
