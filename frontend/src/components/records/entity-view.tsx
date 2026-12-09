"use client";

import { useState } from "react";

import { TagChips } from "@/components/tags/tag-chips";
import Link from "next/link";
import { ArrowLeft, BadgeCheck, GitMerge, ShieldCheck, Split, Trash2, Unlink } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { BffRequestError } from "@/lib/api/client";
import { useFieldHistory } from "@/lib/query/history";
import {
  compareAcrossMembers,
  MAX_COMPARED_MEMBERS,
  useMemberValues,
} from "@/lib/query/member-values";
import { EntityLinksPanel } from "./entity-links-panel";
import { GroupMergeEditor } from "./group-merge-editor";
import { useMassUpdate, type GoldenField } from "@/lib/query/mass-update";
import { useRuns } from "@/lib/query/hooks";
import { goldenAttributes, displayName } from "@/lib/domain/attributes";
import { survivorshipPhrase } from "@/lib/domain/config";
import { relativeTime, shortId } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import { useOrgEntityType } from "@/lib/query/config";
import {
  effectiveRole,
  useEntityDetail,
  useSession,
  type GoldenRecord,
  type LineageRow,
} from "@/lib/query/hooks";
import {
  useDeleteRecords,
  useProtectRecords,
  useSuppressRecords,
  useUnmerge,
  useUnmergePreview,
  useUnmatchRecord,
  useUnverifyRecords,
  useVerifyRecords,
} from "@/lib/query/reviews";
import { describeEntityEvent } from "@/lib/domain/entity-events";
import { splitDescription } from "@/lib/domain/split-preview";
import { useArrivals, useLeaving, useObservedChange } from "@/lib/use-motion";
import { cn } from "@/lib/utils";
import { MergeReceipt, type MergeRequest } from "./merge-receipt";
import { UnmergeReceipt, type UnmergeRequest } from "./unmerge-receipt";
import { FieldHistory } from "./field-history";
import { EnrichPanel } from "./enrich-panel";
import { MergeRecordsDialog } from "./merge-records-dialog";
import { useDatasetSlug } from "@/lib/use-dataset-slug";
import { ROLE_RANK } from "@/lib/domain/roles";

/**
 * Entity detail (design §5.2): the golden record, its members side by side,
 * per-field provenance from golden_lineage, and the entity_events timeline.
 */
export function EntityView({ org, entityId }: { org: string; entityId: string }) {
  const ds = useDatasetSlug();
  const now = useNow();
  const query = useEntityDetail(org, ds, entityId);
  const entityType = useOrgEntityType(org, ds);
  const session = useSession();
  const unmerge = useUnmerge(org, ds, entityId);
  const suppress = useSuppressRecords(org, ds, entityId);
  const protect = useProtectRecords(org, ds, entityId);
  const deleteRecords = useDeleteRecords(org, ds, entityId);
  const verify = useVerifyRecords(org, ds, entityId);
  const unverify = useUnverifyRecords(org, ds, entityId);
  const unmatch = useUnmatchRecord(org, ds, entityId);
  const [marked, setMarked] = useState<ReadonlySet<string>>(new Set());
  const [unmergeMessage, setUnmergeMessage] = useState<string | null>(null);
  const [suppressMessage, setSuppressMessage] = useState<string | null>(null);
  const [protectMessage, setProtectMessage] = useState<string | null>(null);
  const [deleteMessage, setDeleteMessage] = useState<string | null>(null);
  const [verifyMessage, setVerifyMessage] = useState<string | null>(null);
  const [unmatchMessage, setUnmatchMessage] = useState<string | null>(null);
  const [mergeOpen, setMergeOpen] = useState(false);
  // O12c. One attribute's history at a time: the panel is per field, so two
  // open at once would be two answers to one question.
  const [historyAttribute, setHistoryAttribute] = useState<string | null>(null);
  const [restoringSnapshot, setRestoringSnapshot] = useState<number | null>(null);
  const [restoreFailure, setRestoreFailure] = useState<string | null>(null);
  const runs = useRuns(org, ds);
  const restore = useMassUpdate(org, ds);
  // ABOVE the early returns: this is a hook, and calling it after the
  // pending/error branches makes it conditional — React throws the moment the
  // component takes a different path, which is how it broke the entity view
  // entirely rather than just the history panel.
  const history = useFieldHistory(org, ds, entityId, historyAttribute, runs.data ?? []);
  // F1. Member VALUES, not just keys — `members` from the detail read carries
  // only record keys. Same `?key=` endpoint the pair compare grid uses.
  const memberKeys = (query.data?.members ?? []).map((member) => member.record_key);
  const memberValues = useMemberValues(org, ds, memberKeys);
  const [differencesOnly, setDifferencesOnly] = useState(true);
  const [adopting, setAdopting] = useState<string | null>(null);
  const [adoptFailure, setAdoptFailure] = useState<string | null>(null);
  // The last unmerge or merge, as the server answered it: the receipt under the
  // members list follows its apply job, and then reports what the next read
  // shows. One at a time; the latest request is the one being followed.
  const [receipt, setReceipt] = useState<
    { kind: "unmerge"; request: UnmergeRequest } | { kind: "merge"; request: MergeRequest } | null
  >(null);
  const unmergeRequest = receipt?.kind === "unmerge" ? receipt.request : null;
  // Members that leave, and history that arrives, while the page is watched
  // (motion.md, "Seen while watching"). Called before the early returns, with
  // `undefined` while loading, so the data landing is not itself a change.
  const { rows: memberRows, settle: memberLeft } = useLeaving(
    query.data?.members,
    (member) => member.record_key,
  );
  const arrivedEvents = useArrivals(query.data?.events.map((event) => event.id));
  const arrivedMembers = useArrivals(query.data?.members.map((member) => member.record_key));
  // The source-record count, which a merge or a split changes when it lands.
  const countSeen = useObservedChange(query.data?.members.length);
  const role = effectiveRole(session.data, org);
  const isSteward = role !== null && ROLE_RANK[role] >= ROLE_RANK.steward;
  const preview = useUnmergePreview(org, ds, entityId, marked, isSteward);
  const splitPlan = preview.isError || preview.isFetching ? undefined : preview.data;

  if (query.error instanceof BffRequestError && query.error.status === 404) {
    return (
      <div className="mx-auto max-w-4xl py-16 text-center">
        <p className="font-medium">
          {unmergeRequest
            ? // The split landed and re-clustering retired this id: the larger
              // fragment kept a different one. Said, rather than reported as
              // an entity that never existed.
              `${entityId} was retired when the split landed. Its records now belong to other entities.`
            : `No entity ${entityId} in this workspace.`}
        </p>
        <Link href={`/${org}/${ds}/records`} className="text-sm underline">
          Back to records
        </Link>
      </div>
    );
  }
  if (query.isPending || !query.data) {
    return (
      <div className="mx-auto flex w-full max-w-5xl min-w-0 flex-col gap-4">
        <Skeleton className="h-8 w-64" />
        <Skeleton className="h-40 w-full" />
        <Skeleton className="h-64 w-full" />
      </div>
    );
  }

  const { golden, members, lineage, events } = query.data;
  const attributes = goldenAttributes(entityType);
  const lineageByAttribute = new Map<string, LineageRow>(
    lineage.map((row) => [row.attribute, row]),
  );
  const name = displayName(golden, entityType) || entityId;

  return (
    <div
      className="mx-auto flex w-full max-w-5xl min-w-0 flex-col gap-4 lg:gap-6"
      data-testid="entity-view"
    >
      <div>
        <Link
          href={`/${org}/${ds}/records`}
          className="text-muted-foreground mb-2 inline-flex items-center gap-1 text-sm hover:underline"
        >
          <ArrowLeft className="size-3.5" /> Records
        </Link>
        <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
          <h1 className="text-xl font-semibold lg:text-2xl" data-testid="entity-name">
            {name}
          </h1>
          <span className="text-muted-foreground font-mono text-xs">{golden.id}</span>
          {members.length > 1 && (
            // Its old value, then its new one, when a merge or split lands:
            // both real, no count in between.
            <span
              key={countSeen}
              className={cn(
                "bg-secondary text-secondary-foreground inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-xs",
                countSeen > 0 && "animate-rise-in",
              )}
              data-testid="source-record-count"
            >
              <GitMerge className="size-3" />
              {members.length} source records
            </span>
          )}
          <span className="flex-1" />
          {isSteward && (
            <Button
              size="sm"
              variant="outline"
              onClick={() => {
                setMergeOpen(true);
              }}
              data-testid="merge-with-button"
            >
              <GitMerge /> Merge with…
            </Button>
          )}
        </div>
        {/* Beneath the heading rather than inside it: the chips wrap, and a
            wrapping row of tags inside a baseline-aligned heading pushes the
            action buttons onto a second line on mobile. */}
        <div className="mt-2">
          <TagChips org={org} subjectType="entity" subjectId={golden.id} />
        </div>
      </div>

      <MergeRecordsDialog
        org={org}
        source={query.data}
        open={mergeOpen}
        onClose={() => {
          setMergeOpen(false);
        }}
        onDone={(request) => {
          setReceipt({ kind: "merge", request });
        }}
      />

      <Card data-testid="entity-golden">
        <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
          <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
            Golden record — every value explains where it came from
          </CardTitle>
        </CardHeader>
        <CardContent className="p-4 pt-2 lg:p-6 lg:pt-2">
          <div className="grid gap-x-6 gap-y-3 sm:grid-cols-2 lg:grid-cols-3">
            {attributes.map(({ key, label }) => {
              // Golden display attributes are scalar columns; narrow off the
              // binding's `unknown` metadata so the value renders as text.
              const value = golden[key as keyof GoldenRecord] as string | number | null | undefined;
              if (value === null || value === undefined || value === "") return null;
              const provenance = lineageByAttribute.get(key);
              return (
                <div key={key}>
                  <div className="text-muted-foreground flex items-baseline gap-2 text-xs">
                    {label}
                    {/* O12c. Per field rather than one panel for the record: the
                        question is always about a particular value, and a
                        record-level history would make the reader hunt. */}
                    <button
                      type="button"
                      onClick={() => {
                        setHistoryAttribute(historyAttribute === key ? null : key);
                        setRestoreFailure(null);
                      }}
                      className="hover:text-foreground underline underline-offset-2"
                      data-testid={`history-${key}`}
                    >
                      history
                    </button>
                  </div>
                  <div className="text-sm font-medium">{String(value)}</div>
                  {provenance && (
                    <div
                      className="text-muted-foreground mt-0.5 text-[11px]"
                      data-testid={`lineage-${key}`}
                    >
                      from {provenance.source_system}:{provenance.source_record_id}
                      {survivorshipPhrase(provenance.rule) !== null &&
                        `, ${survivorshipPhrase(provenance.rule) ?? ""}`}{" "}
                      <span className="font-mono">({provenance.rule})</span>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
          {historyAttribute !== null && (
            <div className="mt-3">
              <FieldHistory
                attribute={historyAttribute}
                rows={history.rows}
                pending={history.pending}
                canRestore={isSteward}
                restoringSnapshot={restoringSnapshot}
                failure={restoreFailure}
                onClose={() => {
                  setHistoryAttribute(null);
                }}
                onRestore={(row) => {
                  setRestoreFailure(null);
                  setRestoringSnapshot(row.snapshot);
                  // Through the EXISTING audited override path, not a new one:
                  // the old value becomes current by the same mechanism a human
                  // typing it would use, so the audit log records who restored
                  // what and nothing in the past is rewritten.
                  restore.mutate(
                    [
                      {
                        entity_id: entityId,
                        attribute: historyAttribute as GoldenField,
                        ...(row.value === null ? { clear: true } : { value: row.value }),
                      },
                    ],
                    {
                      onSettled: () => {
                        setRestoringSnapshot(null);
                      },
                      onSuccess: () => {
                        setHistoryAttribute(null);
                      },
                      onError: (error) => {
                        setRestoreFailure(
                          error instanceof BffRequestError
                            ? error.message
                            : "could not restore that value",
                        );
                      },
                    },
                  );
                }}
              />
            </div>
          )}
        </CardContent>
      </Card>

      {members.length > 1 && (
        <Card data-testid="entity-merge-editor">
          <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
            <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
              Merge editor
            </CardTitle>
          </CardHeader>
          <CardContent className="p-4 pt-2 lg:p-6 lg:pt-2">
            {/* F1. Only for a group: a single-member entity has nothing to
                compare, and a one-column table is a worse way to read one
                record than the grid above. */}
            <GroupMergeEditor
              fields={compareAcrossMembers(
                attributes.map(({ key }) => key),
                golden,
                memberValues.data?.items ?? [],
              )}
              memberKeys={(memberValues.data?.items ?? []).map((item) => item.record_key)}
              notShown={Math.max(0, members.length - MAX_COMPARED_MEMBERS)}
              pending={memberValues.isPending}
              canEdit={isSteward}
              applying={adopting}
              failure={adoptFailure}
              differencesOnly={differencesOnly}
              onToggleDifferences={setDifferencesOnly}
              verifiedCells={
                new Set(
                  (memberValues.data?.items ?? []).flatMap((item) =>
                    (item.verified_attributes ?? []).map(
                      (attribute) => `${item.record_key}:${attribute}`,
                    ),
                  ),
                )
              }
              verifying={verify.isPending || unverify.isPending}
              onToggleVerifyCell={(recordKey, attribute, verified) => {
                setAdoptFailure(null);
                const failureMessage = "could not change that verification";
                const onError = (error: unknown) => {
                  setAdoptFailure(
                    error instanceof BffRequestError ? error.message : failureMessage,
                  );
                };
                if (verified) {
                  unverify.mutate({ records: [recordKey], attribute }, { onError });
                } else {
                  verify.mutate({ records: [recordKey], attribute }, { onError });
                }
              }}
              onAdopt={(attribute, value) => {
                setAdoptFailure(null);
                setAdopting(attribute);
                // The SAME audited override path O12c's restore uses — there is
                // no merge-specific write, so the audit log cannot tell this
                // from a typed edit, which is correct: it is one.
                restore.mutate(
                  [{ entity_id: entityId, attribute: attribute as GoldenField, value }],
                  {
                    onSettled: () => {
                      setAdopting(null);
                    },
                    onError: (error) => {
                      setAdoptFailure(
                        error instanceof BffRequestError
                          ? error.message
                          : "could not adopt that value",
                      );
                    },
                  },
                );
              }}
            />
          </CardContent>
        </Card>
      )}

      {isSteward && <EnrichPanel org={org} entityId={entityId} golden={golden} />}

      {/* E11b. Below the merge editor, not beside it: someone on this page is
          usually deciding whether the MEMBERS belong together, and linking is
          the answer once they have decided the members are right and some
          other entity is related. Offering the subtler tool first would invite
          a link where a merge was meant. */}
      <EntityLinksPanel org={org} entityId={entityId} canEdit={isSteward} />

      <Card data-testid="entity-members" data-tour="golden-record">
        <CardHeader className="flex-col items-start gap-2 space-y-0 p-4 pb-1 sm:flex-row sm:items-center sm:justify-between lg:p-6 lg:pb-2">
          <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
            Members
          </CardTitle>
          {isSteward && members.length > 1 && (
            <div className="flex flex-wrap gap-2">
              <Button
                size="sm"
                variant="outline"
                disabled={!splitPlan || unmerge.isPending}
                data-testid="unmerge-button"
                onClick={() => {
                  if (!splitPlan) return;
                  setUnmergeMessage(null);
                  unmerge.mutate(splitPlan, {
                    onSuccess: (result) => {
                      setMarked(new Set());
                      // Nothing is removed here: the split is a lake change and
                      // lands with its apply job. The receipt follows it.
                      setReceipt({
                        kind: "unmerge",
                        request: {
                          status: result.status,
                          pairs: result.pairs,
                          applyJob: result.apply_job ?? null,
                          records: splitPlan.records,
                          before: members.map((member) => member.record_key),
                        },
                      });
                    },
                    onError: (error) => {
                      setUnmergeMessage(
                        error instanceof BffRequestError ? error.message : "unmerge failed",
                      );
                      if (error instanceof BffRequestError && error.status === 409) {
                        void preview.refetch();
                      }
                    },
                  });
                }}
              >
                <Split />
                Unmerge {marked.size > 0 ? `${String(marked.size)} ` : ""}selected
              </Button>
              <Button
                size="sm"
                variant="outline"
                disabled={marked.size === 0 || suppress.isPending}
                data-testid="suppress-button"
                onClick={() => {
                  setSuppressMessage(null);
                  suppress.mutate([...marked], {
                    onSuccess: (result) => {
                      setMarked(new Set());
                      setSuppressMessage(
                        `excluded ${String(result.suppressed)} record${result.suppressed === 1 ? "" : "s"} — they drop out when the current run finishes`,
                      );
                    },
                    onError: (error) => {
                      setSuppressMessage(
                        error instanceof BffRequestError ? error.message : "exclude failed",
                      );
                    },
                  });
                }}
              >
                Exclude {marked.size > 0 ? `${String(marked.size)} ` : ""}selected
              </Button>
              <Button
                size="sm"
                variant="outline"
                disabled={marked.size === 0 || protect.isPending}
                data-testid="protect-button"
                onClick={() => {
                  setProtectMessage(null);
                  protect.mutate([...marked], {
                    onSuccess: (result) => {
                      setMarked(new Set());
                      setProtectMessage(
                        `protected ${String(result.protected)} record${result.protected === 1 ? "" : "s"} — ${result.protected === 1 ? "it stays" : "they stay"} the surviving master when the current run finishes`,
                      );
                    },
                    onError: (error) => {
                      setProtectMessage(
                        error instanceof BffRequestError ? error.message : "protect failed",
                      );
                    },
                  });
                }}
              >
                Protect {marked.size > 0 ? `${String(marked.size)} ` : ""}selected
              </Button>
              <Button
                size="sm"
                variant="outline"
                disabled={marked.size === 0 || verify.isPending}
                data-testid="verify-button"
                data-er-action="records.verify"
                onClick={() => {
                  setVerifyMessage(null);
                  verify.mutate(
                    { records: [...marked] },
                    {
                      onSuccess: (result) => {
                        setMarked(new Set());
                        setVerifyMessage(
                          `verification queued for ${String(result.verified)} record${result.verified === 1 ? "" : "s"} — the flag appears when the correction run finishes`,
                        );
                      },
                      onError: (error) => {
                        setVerifyMessage(
                          error instanceof BffRequestError ? error.message : "verify failed",
                        );
                      },
                    },
                  );
                }}
              >
                <BadgeCheck />
                Verify {marked.size > 0 ? `${String(marked.size)} ` : ""}selected
              </Button>
              <Button
                size="sm"
                variant="outline"
                disabled={marked.size !== 1 || unmatch.isPending}
                data-testid="unmatch-button"
                data-er-action="records.unmatch"
                title={
                  marked.size === 1
                    ? "Never group this record with the rest of the group again"
                    : "Select exactly one member to unmatch"
                }
                onClick={() => {
                  const [recordKey] = [...marked];
                  if (recordKey === undefined) return;
                  setUnmatchMessage(null);
                  unmatch.mutate(recordKey, {
                    onSuccess: () => {
                      setMarked(new Set());
                      setUnmatchMessage(
                        `unmatch queued for ${recordKey} — it will stay apart from the current members after the correction run finishes`,
                      );
                    },
                    onError: (error) => {
                      setUnmatchMessage(
                        error instanceof BffRequestError ? error.message : "unmatch failed",
                      );
                    },
                  });
                }}
              >
                <Unlink />
                Unmatch selected
              </Button>
              <Button
                size="sm"
                variant="outline"
                disabled={marked.size === 0 || deleteRecords.isPending}
                data-testid="delete-button"
                data-er-action="records.delete"
                onClick={() => {
                  setDeleteMessage(null);
                  deleteRecords.mutate([...marked], {
                    onSuccess: (result) => {
                      setMarked(new Set());
                      setDeleteMessage(
                        `deletion queued for ${String(result.deleted)} record${result.deleted === 1 ? "" : "s"} — ${result.deleted === 1 ? "it leaves" : "they leave"} the dataset when the correction run finishes`,
                      );
                    },
                    onError: (error) => {
                      // A 409 names the protected records — that message is the
                      // useful part, so surface the server's words verbatim.
                      setDeleteMessage(
                        error instanceof BffRequestError ? error.message : "delete failed",
                      );
                    },
                  });
                }}
              >
                <Trash2 />
                Delete {marked.size > 0 ? `${String(marked.size)} ` : ""}selected
              </Button>
            </div>
          )}
        </CardHeader>
        <CardContent className="overflow-x-auto p-4 pt-2 lg:p-6 lg:pt-2">
          {unmergeMessage && (
            <p className="text-muted-foreground mb-2 text-xs" data-testid="unmerge-status">
              {unmergeMessage}
            </p>
          )}
          {suppressMessage && (
            <p className="text-muted-foreground mb-2 text-xs" data-testid="suppress-status">
              {suppressMessage}
            </p>
          )}
          {protectMessage && (
            <p className="text-muted-foreground mb-2 text-xs" data-testid="protect-status">
              {protectMessage}
            </p>
          )}
          {deleteMessage && (
            <p className="text-muted-foreground mb-2 text-xs" data-testid="delete-status">
              {deleteMessage}
            </p>
          )}
          {verifyMessage && (
            <p className="text-muted-foreground mb-2 text-xs" data-testid="verify-status">
              {verifyMessage}
            </p>
          )}
          {unmatchMessage && (
            <p className="text-muted-foreground mb-2 text-xs" data-testid="unmatch-status">
              {unmatchMessage}
            </p>
          )}
          <table className="w-full min-w-[28rem] text-sm">
            <thead>
              <tr className="text-muted-foreground border-b text-left text-xs uppercase">
                {isSteward && members.length > 1 && <th className="w-8 py-1.5" />}
                <th className="py-1.5 pr-4 font-medium">Source</th>
                <th className="py-1.5 pr-4 font-medium">Record id</th>
                <th className="py-1.5 pr-4 font-medium">Assigned</th>
                <th className="py-1.5 font-medium">Run</th>
              </tr>
            </thead>
            <tbody>
              {memberRows.map(({ row: member, leaving }) => (
                <tr
                  key={member.record_key}
                  // A member a fresh read no longer holds folds away rather than
                  // vanishing, so the eye sees which row went (useLeaving).
                  className={cn(
                    "border-b last:border-0",
                    leaving && "animate-row-leave origin-top",
                    !leaving && arrivedMembers.has(member.record_key) && "animate-rise-in",
                  )}
                  aria-hidden={leaving || undefined}
                  // The row goes when its exit has played, not on a timer a
                  // slow frame could beat.
                  onAnimationEnd={
                    leaving
                      ? () => {
                          memberLeft(member.record_key);
                        }
                      : undefined
                  }
                  data-testid={leaving ? `leaving-${member.record_key}` : undefined}
                >
                  {isSteward && members.length > 1 && (
                    <td className="py-2 pr-2">
                      <input
                        type="checkbox"
                        disabled={leaving}
                        checked={marked.has(member.record_key)}
                        aria-label={`Split out ${member.record_key}`}
                        data-testid={`mark-${member.record_key}`}
                        onChange={() => {
                          setMarked((current) => {
                            const next = new Set(current);
                            if (next.has(member.record_key)) next.delete(member.record_key);
                            else next.add(member.record_key);
                            return next;
                          });
                        }}
                        // The brand token, not the user-agent accent: selection is the brand's job (frontend-design-system).
                        className="accent-brand size-4"
                      />
                    </td>
                  )}
                  <td className="py-2 pr-4 font-medium">{member.source_system}</td>
                  <td className="py-2 pr-4 font-mono text-xs">
                    <span className="inline-flex items-center gap-2">
                      {member.source_record_id}
                      {member.protected && (
                        <span
                          className="inline-flex items-center gap-1 font-sans font-medium"
                          title="Protected — pinned as master; cannot be deleted, unmatched or merged as a non-master"
                          data-testid={`protected-${member.record_key}`}
                        >
                          <ShieldCheck className="size-3.5" aria-hidden />
                          protected
                        </span>
                      )}
                      {member.verified && (
                        <span
                          className="inline-flex items-center gap-1 font-sans font-medium"
                          title="Verified — a steward confirmed this row"
                          data-testid={`verified-${member.record_key}`}
                        >
                          <BadgeCheck className="size-3.5" aria-hidden />
                          verified
                        </span>
                      )}
                      {!leaving && unmergeRequest?.records.includes(member.record_key) && (
                        // Still a member: the split lands with its apply job,
                        // and the receipt below follows that job.
                        <span
                          className="text-muted-foreground font-sans text-xs"
                          data-testid={`split-requested-${member.record_key}`}
                        >
                          split requested
                        </span>
                      )}
                    </span>
                  </td>
                  <td className="text-muted-foreground py-2 pr-4 text-xs">
                    <time dateTime={member.assigned_at ?? undefined} title={member.assigned_at}>
                      {relativeTime(member.assigned_at, now)}
                    </time>
                  </td>
                  <td
                    className="text-muted-foreground py-2 font-mono text-xs"
                    title={member.run_id ?? undefined}
                  >
                    {member.run_id ? shortId(member.run_id) : "—"}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          {(isSteward && members.length > 1) || receipt ? (
            // Below the list, so a line appearing never moves a row under the
            // cursor while records are being ticked. Its height is held while
            // records can be ticked, so the card does not jump either. What
            // the ticked records will do, until Unmerge is pressed; then what
            // is happening, and what did. One position for every state, so a
            // receipt is never remounted as the member count changes.
            <div
              className={cn("mt-3", isSteward && members.length > 1 && "min-h-10")}
              data-testid="members-footer"
            >
              {isSteward && marked.size > 0 ? (
                <p
                  className="text-muted-foreground text-sm"
                  data-testid="split-preview"
                  aria-live="polite"
                >
                  {splitPlan
                    ? splitDescription(splitPlan)
                    : preview.isError
                      ? preview.error instanceof BffRequestError
                        ? preview.error.message
                        : "Could not check the split."
                      : "Checking the split…"}
                </p>
              ) : receipt?.kind === "unmerge" ? (
                <UnmergeReceipt
                  org={org}
                  ds={ds}
                  entityId={entityId}
                  request={receipt.request}
                  members={members.map((member) => member.record_key)}
                />
              ) : receipt?.kind === "merge" ? (
                <MergeReceipt
                  org={org}
                  ds={ds}
                  entityId={entityId}
                  request={receipt.request}
                  members={members.map((member) => member.record_key)}
                />
              ) : null}
            </div>
          ) : null}
        </CardContent>
      </Card>

      <Card data-testid="entity-timeline">
        <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
          <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
            History
          </CardTitle>
        </CardHeader>
        <CardContent className="p-4 pt-2 lg:p-6 lg:pt-2">
          {events.length === 0 ? (
            <p className="text-muted-foreground text-sm">No recorded events.</p>
          ) : (
            <ol className="relative flex flex-col gap-3 border-l pl-4">
              {events.map((event) => (
                <li
                  key={event.id}
                  // An event that lands while the page is watched (a split this
                  // steward asked for, say) rises in; the history it joins
                  // does not move.
                  className={cn(
                    "text-sm wrap-anywhere",
                    arrivedEvents.has(event.id) && "animate-rise-in",
                  )}
                  data-testid={`event-${event.event_type}`}
                >
                  <span className="bg-border absolute -left-[3px] mt-1.5 size-1.5 rounded-full" />
                  <span className="font-medium">{describeEntityEvent(event)}</span>
                  <span className="text-muted-foreground block text-xs sm:ml-2 sm:inline">
                    <time dateTime={event.occurred_at} title={event.occurred_at}>
                      {relativeTime(event.occurred_at, now)}
                    </time>{" "}
                    · <span title={event.run_id}>run {shortId(event.run_id)}</span>
                  </span>
                </li>
              ))}
            </ol>
          )}
        </CardContent>
      </Card>
    </div>
  );
}
