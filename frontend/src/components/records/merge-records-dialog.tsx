"use client";

import { useEffect, useMemo, useState } from "react";
import { GitMerge, Search } from "lucide-react";

import { Button } from "@/components/ui/button";
import { DIALOG_SHEET, Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { goldenAttributes, displayName } from "@/lib/domain/attributes";
import { useOrgEntityType } from "@/lib/query/config";
import { diffFields } from "@/lib/domain/field-diff";
import { BffRequestError } from "@/lib/api/client";
import { useGoldenRecords, type EntityDetail, type GoldenRecord } from "@/lib/query/hooks";
import { useConfirmEntityMerge, useEntityMergePreview } from "@/lib/query/reviews";
import { cn } from "@/lib/utils";
import { useDatasetSlug } from "@/lib/use-dataset-slug";
import type { MergeRequest } from "./merge-receipt";

/** Search for a target and present Rust's proposed merge for confirmation. */
export function MergeRecordsDialog({
  org,
  source,
  open,
  onClose,
  onDone,
}: {
  org: string;
  source: EntityDetail;
  open: boolean;
  onClose: () => void;
  /** The merge as the server took it: the entity page's receipt follows it. */
  onDone: (request: MergeRequest) => void;
}) {
  const ds = useDatasetSlug();
  const [q, setQ] = useState("");
  const [debounced, setDebounced] = useState("");
  const [targetId, setTargetId] = useState<string | null>(null);
  const confirmation = useConfirmEntityMerge(org, ds, source.golden.id);

  useEffect(() => {
    const handle = setTimeout(() => {
      setDebounced(q);
    }, 250);
    return () => {
      clearTimeout(handle);
    };
  }, [q]);

  useEffect(() => {
    if (open) {
      setQ("");
      setDebounced("");
      setTargetId(null);
    }
  }, [open]);

  const entityType = useOrgEntityType(org, ds);
  const search = useGoldenRecords(org, ds, debounced);
  const preview = useEntityMergePreview(org, ds, source.golden.id, targetId, open);
  const candidates = useMemo(
    () =>
      (search.data?.pages ?? [])
        .flatMap((page) => page.items)
        .filter((row) => row.id !== source.golden.id)
        .slice(0, 8),
    [search.data, source.golden.id],
  );

  const plan = preview.data;
  const comparison = plan
    ? diffFields(goldenAttributes(entityType), plan.source, plan.target)
    : null;

  function confirmMerge() {
    if (!plan) return;
    confirmation.mutate(
      { target_id: plan.target.id, version: plan.version },
      {
        onSuccess: (result) => {
          onDone({
            applyJob: result.apply_job,
            target: {
              id: plan.target.id,
              name: displayName(plan.target, entityType) || plan.target.id,
            },
            before: plan.source_members,
          });
          onClose();
        },
        onError: (error) => {
          if (error instanceof BffRequestError && error.status === 409) {
            void preview.refetch();
          }
        },
      },
    );
  }

  return (
    // On the dialog primitive (#1378): the focus stays in it, Escape closes it
    // wherever focus is, and it drops out rather than vanishing. Kept mounted
    // by its parent, which is what lets the exit play.
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
    >
      <DialogContent
        // The heading names it; there is no separate description.
        aria-describedby={undefined}
        className={cn(DIALOG_SHEET, "max-w-2xl gap-3 rounded-lg p-5 shadow-xl")}
        data-testid="merge-dialog"
      >
        <DialogTitle className="flex items-center gap-2 pr-10 text-base leading-normal">
          <GitMerge className="size-4" /> Merge{" "}
          {displayName(source.golden, entityType) || source.golden.id} with…
        </DialogTitle>

        {targetId === null ? (
          <>
            <label className="relative block">
              <Search className="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2" />
              <Input
                autoFocus
                value={q}
                onChange={(event) => {
                  setQ(event.target.value);
                }}
                placeholder="Search records by name or email"
                className="pl-8"
                aria-label="Search for the entity to merge with"
                data-testid="merge-search"
              />
            </label>
            {search.isPending && debounced ? (
              <Skeleton className="h-24 w-full" />
            ) : (
              <div className="overflow-hidden rounded-md border">
                {candidates.length === 0 ? (
                  <p className="text-muted-foreground p-4 text-center text-sm">
                    {debounced ? "No other entities match." : "Type to search."}
                  </p>
                ) : (
                  candidates.map((row: GoldenRecord) => (
                    <button
                      key={row.id}
                      onClick={() => {
                        confirmation.reset();
                        setTargetId(row.id);
                      }}
                      className="hover:bg-accent flex w-full items-center gap-2 border-b px-3 py-2 text-left text-sm last:border-0"
                      data-testid={`merge-candidate-${row.id}`}
                    >
                      <span className="min-w-0 flex-1 truncate">
                        {displayName(row, entityType) || row.id}
                      </span>
                      <span className="text-muted-foreground truncate text-xs">
                        {row.email ?? ""}
                      </span>
                    </button>
                  ))
                )}
              </div>
            )}
          </>
        ) : preview.isError ? (
          <>
            <p role="alert" className="text-negative text-sm">
              {preview.error.message}
            </p>
            <Button
              variant="outline"
              onClick={() => {
                setTargetId(null);
              }}
            >
              Back
            </Button>
          </>
        ) : !plan || !comparison ? (
          <Skeleton className="h-40 w-full" />
        ) : (
          <>
            <div className="overflow-hidden rounded-md border text-sm" data-testid="merge-compare">
              <div className="bg-muted/50 grid grid-cols-[8rem_1fr_1fr] gap-2 border-b px-3 py-2 text-xs font-medium">
                <span>Field</span>
                <span className="truncate">
                  {displayName(plan.source, entityType) || "this entity"}
                </span>
                <span className="truncate">{displayName(plan.target, entityType) || "target"}</span>
              </div>
              {/* Not animated. These rows carry `text-muted-foreground`,
               * whose contrast is tuned to exactly the 4.5:1 floor, so any
               * opacity below 1 puts them under it. The panel's own
               * `lift-in` already marks the arrival of the whole comparison;
               * animating the rows as well would buy nothing and cost the
               * one thing this surface cannot spend. */}
              {comparison.map((row) => (
                <div
                  key={row.key}
                  className={cn(
                    "grid grid-cols-[8rem_1fr_1fr] gap-2 border-b px-3 py-1.5 last:border-0",
                    !row.same && "bg-muted",
                  )}
                >
                  <span className="text-muted-foreground text-xs">{row.label}</span>
                  <span className="truncate">{row.a ?? "—"}</span>
                  <span className="truncate">{row.b ?? "—"}</span>
                </div>
              ))}
            </div>
            <p className="text-muted-foreground text-xs">
              Confirming writes a durable always-rule between the two entities&apos; records;
              survivorship decides each golden field. Differing fields are highlighted.
            </p>
            {confirmation.error && (
              <p role="alert" className="text-negative text-sm">
                {confirmation.error.message}
              </p>
            )}
            <div className="flex justify-end gap-2">
              <Button
                variant="outline"
                onClick={() => {
                  setTargetId(null);
                }}
              >
                Back
              </Button>
              <Button
                disabled={confirmation.isPending || preview.isFetching}
                onClick={confirmMerge}
                data-er-action="records.merge.confirm"
                data-testid="merge-confirm"
              >
                <GitMerge /> Merge entities
              </Button>
            </div>
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}
