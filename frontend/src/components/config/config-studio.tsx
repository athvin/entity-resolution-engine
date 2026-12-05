"use client";

import { useEffect, useState } from "react";
import Link from "next/link";
import { History, LayoutTemplate, Rocket } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { PageHeader } from "@/components/ui/page-header";
import { BffRequestError } from "@/lib/api/client";
import {
  applyEdits,
  changedRanks,
  diffLines,
  parseConfig,
  TIER_COST_COPY,
  tierForEdits,
  type BlockingRule,
  type ComparisonSpec,
  type ConfigTransforms,
  type ReplacementDictionaries,
  type StudioEdits,
  type Thresholds,
} from "@/lib/domain/config";
import type { DiffLine } from "@/lib/domain/config";
import { CONFIG_TEMPLATES } from "@/lib/domain/config-templates";
import { bandShift, thresholdChange } from "@/lib/domain/bands";
import { histogramBands, storedPairs } from "@/lib/domain/distributions";
import {
  useActiveConfig,
  useConfigVersion,
  useConfigVersions,
  useCreateDraft,
  usePublish,
} from "@/lib/query/config";
import { useDistributions } from "@/lib/query/distributions";
import { extractBlock, isExplainableBlock } from "@/lib/config-ai/blocks";
import { useDraftFromProse, useExplainRule, useStarterConfig } from "@/lib/query/config-ai";
import { promotableOrgs, useCompareConfigs, useImportConfig } from "@/lib/query/promote";
import { PromotePanel } from "./promote-panel";
import { effectiveRole, useJob, useSession } from "@/lib/query/hooks";
import { JobRail } from "@/components/runs/pipeline-rail";
import { RunMorph, runOpenLink } from "@/components/runs/run-morph";
import { jobKindLabel } from "@/lib/domain/run-kinds";
import { cn } from "@/lib/utils";
import { BlockingEditor } from "./blocking-editor";
import { BlockingFunnel } from "./blocking-funnel";
import { ConfigAiPanel } from "./config-ai-panel";
import { ComparisonEditor } from "./comparison-editor";
import { SourceTrustEditor } from "./source-trust-editor";
import { SurvivorshipEditor } from "./survivorship-editor";
import { SurvivorshipPreviewPanel } from "./survivorship-preview";
import { SurvivorshipSuggestions } from "./survivorship-suggestions";
import { useSurvivorshipPreview } from "@/lib/query/survivorship-preview";
import { useSurvivorshipSuggestion } from "@/lib/query/survivorship-suggest";
import { ReplacementDictionariesEditor } from "./replacement-dictionaries-editor";
import { ThresholdEditor } from "./threshold-editor";
import { TransformBuilder } from "./transform-builder";
import { useDatasetSlug } from "@/lib/use-dataset-slug";

function SectionTitle({ children }: { children: React.ReactNode }) {
  return (
    <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
      {children}
    </CardTitle>
  );
}

function VersionHistory({ org }: { org: string }) {
  const ds = useDatasetSlug();
  const versions = useConfigVersions(org, ds);
  const [compare, setCompare] = useState<[number, number] | null>(null);
  const before = useConfigVersion(org, ds, compare ? compare[0] : null);
  const after = useConfigVersion(org, ds, compare ? compare[1] : null);

  return (
    <Card data-testid="version-history">
      <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
        <SectionTitle>Version history</SectionTitle>
      </CardHeader>
      <CardContent className="flex flex-col gap-2 p-4 pt-2 lg:p-6 lg:pt-2">
        {/*
          A heading with nothing under it says "this config has no history",
          which is false while the query is still in flight — and it was the
          page's only nondeterministic element: the card renders 62px empty and
          82px once a version arrives, so a full-page screenshot caught one or
          the other and the visual tier flaked roughly two runs in five. A
          skeleton shaped like the row it replaces is both the honest state and
          the stable one.
        */}
        {versions.isPending && <Skeleton className="h-5 w-64" data-testid="versions-loading" />}
        {!versions.isPending && (versions.data ?? []).length === 0 && (
          <p className="text-muted-foreground text-sm">
            No versions yet — publishing one starts the history.
          </p>
        )}
        {(versions.data ?? []).map((row, index, all) => (
          <div key={row.version} className="flex flex-wrap items-center gap-2 text-sm">
            <History className="text-muted-foreground size-4" />
            <span className="font-medium">v{row.version}</span>
            <span
              className={cn(
                "rounded-full px-2 py-0.5 text-xs",
                // Filled vs muted: the live version has to be findable at a
                // glance. Fill carries it; "published" is a fact about the
                // version, not a state that went well or badly, so no state colour.
                row.state === "published"
                  ? "bg-foreground text-background font-medium"
                  : "bg-muted text-muted-foreground",
              )}
            >
              {row.state}
              {row.tier ? ` · tier ${row.tier}` : ""}
            </span>
            <span className="text-muted-foreground max-w-56 truncate text-xs">
              {row.created_by}
            </span>
            <span className="text-muted-foreground text-xs">{row.created_at}</span>
            {index < all.length - 1 && (
              <button
                type="button"
                className="text-muted-foreground text-xs underline-offset-2 hover:underline"
                data-testid={`diff-${String(row.version)}`}
                onClick={() => {
                  const previous = all[index + 1];
                  if (previous) setCompare([previous.version, row.version]);
                }}
              >
                diff vs v{all[index + 1]?.version}
              </button>
            )}
          </div>
        ))}

        {compare && before.data && after.data && (
          <div className="mt-2 rounded-md border" data-testid="version-diff">
            <div className="text-muted-foreground flex items-center justify-between border-b px-3 py-1.5 text-xs">
              <span>
                v{compare[0]} → v{compare[1]}
              </span>
              <button
                type="button"
                className="underline-offset-2 hover:underline"
                onClick={() => {
                  setCompare(null);
                }}
              >
                close
              </button>
            </div>
            <pre className="max-h-72 overflow-auto p-3 font-mono text-xs">
              {diffLines(before.data.yaml, after.data.yaml)
                .filter((line, _, all) => all.some((l) => l.kind !== "same"))
                .map((line, index) => (
                  <div
                    key={index}
                    className={cn(
                      // The rendered "+ " / "- " prefix is the direction; these
                      // only need to separate changed lines from context.
                      line.kind === "added" && "bg-positive-subtle font-medium",
                      line.kind === "removed" && "bg-negative-subtle",
                    )}
                  >
                    {line.kind === "added" ? "+ " : line.kind === "removed" ? "- " : "  "}
                    {line.text}
                  </div>
                ))}
            </pre>
          </div>
        )}
      </CardContent>
    </Card>
  );
}

interface StudioTarget {
  /** Open the transform builder on this source and field (#1698). */
  transformSource?: string | undefined;
  transformAttribute?: string | undefined;
}

export function ConfigStudio({ org, ...target }: { org: string } & StudioTarget) {
  const ds = useDatasetSlug();
  return <ConfigStudioForDataset key={`${org}:${ds}`} org={org} {...target} />;
}

function ConfigStudioForDataset({
  org,
  transformSource,
  transformAttribute,
}: { org: string } & StudioTarget) {
  const ds = useDatasetSlug();
  const active = useActiveConfig(org, ds);
  const distributions = useDistributions(org, ds);
  const session = useSession();
  const createDraft = useCreateDraft(org, ds);
  const publish = usePublish(org, ds);
  const role = effectiveRole(session.data, org);
  const isAdmin = role === "admin";
  // The preview answers with golden values for sampled entities, so the
  // server serves it to stewards and admins only (#1616).
  const canPreview = role === "admin" || role === "steward";
  // The transform builder shows raw delivered values, which the server also
  // serves to stewards and admins only (#1615).
  const canSeeRawValues = canPreview;

  const [thresholds, setThresholds] = useState<Thresholds | null>(null);
  const [survivorship, setSurvivorship] = useState<Record<string, string[]> | null>(null);
  const [blocking, setBlocking] = useState<BlockingRule[] | null>(null);
  const [comparisons, setComparisons] = useState<Record<string, ComparisonSpec> | null>(null);
  const [replacementDictionaries, setReplacementDictionaries] =
    useState<ReplacementDictionaries | null>(null);
  const [transforms, setTransforms] = useState<ConfigTransforms | null>(null);
  const [sourceRanks, setSourceRanks] = useState<Record<string, number> | null>(null);
  const [blockingErrorIndex, setBlockingErrorIndex] = useState<number | null>(null);
  const [publishError, setPublishError] = useState<string | null>(null);
  // V7's panel state. Kept here rather than inside the panel so the panel stays
  // props-only and its render branches are testable without a query client.
  const draftFromProse = useDraftFromProse(org, ds);
  const explainRule = useExplainRule(org, ds);
  const starterConfig = useStarterConfig(org, ds);
  // O9. The candidate list comes from the SESSION's memberships, so it offers
  // only orgs this person administers; the server checks both sides anyway.
  const compareConfigs = useCompareConfigs(org, ds);
  const importConfig = useImportConfig(org, ds);
  const candidates = promotableOrgs(session.data?.memberships ?? [], org);
  const [promoteTarget, setPromoteTarget] = useState("");
  const [promoteDiff, setPromoteDiff] = useState<DiffLine[] | null>(null);
  const [promoteTheirVersion, setPromoteTheirVersion] = useState<number | null>(null);
  const [promoteNote, setPromoteNote] = useState<string | null>(null);
  const [promoteFailure, setPromoteFailure] = useState<string | null>(null);
  const [aiInstruction, setAiInstruction] = useState("");
  const [aiBlock, setAiBlock] = useState<string>("blocking");
  const [aiExplanation, setAiExplanation] = useState<string | null>(null);
  const [aiSummary, setAiSummary] = useState<string | null>(null);
  const [aiDeclined, setAiDeclined] = useState<string | null>(null);
  const [aiFailure, setAiFailure] = useState<string | null>(null);
  const [published, setPublished] = useState<{
    version: number;
    tier: string | null;
    jobs: string[];
    /** Profile-derived advice about the config that just went live. */
    advisories: string[];
    /**
     * What the publish did to the thresholds, said in the confirmation: the
     * values, and the stored pairs that change band, as the editor counted them.
     */
    thresholds: { change: string; shift: string | null } | null;
  } | null>(null);

  // Seed the edit state from the active config exactly once per load.
  useEffect(() => {
    if (active.data && survivorship === null) {
      const view = parseConfig(active.data.yaml);
      if (view.thresholds) setThresholds(view.thresholds);
      setSurvivorship(view.survivorship);
      setBlocking(view.blocking);
      setComparisons(view.comparisons);
      setReplacementDictionaries(view.replacementDictionaries);
      setTransforms(view.transforms);
      setSourceRanks(view.sourceRanks);
    }
  }, [active.data, survivorship]);

  // The survivorship preview's draft: the published document with ONLY the
  // rules and the source trust edited, so the sample beside the editor answers
  // "what do these edits do to golden records" and nothing else (#1616).
  // Computed before the early returns below, because the hook must be.
  const previewYaml = (() => {
    if (!active.data || survivorship === null || !canPreview) return null;
    const published = parseConfig(active.data.yaml);
    const moved = sourceRanks ? changedRanks(published.sourceRanks, sourceRanks) : {};
    const rulesChanged = JSON.stringify(published.survivorship) !== JSON.stringify(survivorship);
    return applyEdits(active.data.yaml, {
      ...(rulesChanged ? { survivorship } : {}),
      ...(Object.keys(moved).length > 0 ? { sourcePriority: moved } : {}),
    });
  })();
  const survivorshipPreview = useSurvivorshipPreview(org, ds, previewYaml);
  // #1617: a suggestion over the same draft the preview reads, so what it
  // proposes is relative to the edits already made.
  const survivorshipSuggestion = useSurvivorshipSuggestion(org, ds);

  if (active.error instanceof BffRequestError && active.error.status === 404) {
    return (
      <p className="text-muted-foreground py-16 text-center text-sm">
        No published config yet — provisioning seeds v1.
      </p>
    );
  }
  if (active.isError) {
    return (
      <div role="alert" className="flex flex-col items-center gap-3 py-16">
        <p>Could not load this configuration. Retry before editing or publishing.</p>
        <Button
          variant="outline"
          onClick={() => {
            void active.refetch();
          }}
        >
          Retry
        </Button>
      </div>
    );
  }
  if (active.isPending || survivorship === null) {
    return <Skeleton className="h-96 w-full" />;
  }

  const view = parseConfig(active.data.yaml);
  // Only sections that actually changed ride the edit — an untouched block
  // must never cost its rebuild tier.
  const changed = (a: unknown, b: unknown) => JSON.stringify(a) !== JSON.stringify(b);
  const edits: StudioEdits = {
    ...(thresholds && changed(view.thresholds, thresholds) ? { thresholds } : {}),
    ...(changed(view.survivorship, survivorship) ? { survivorship } : {}),
    ...(blocking && changed(view.blocking, blocking) ? { blocking } : {}),
    ...(comparisons && changed(view.comparisons, comparisons) ? { comparisons } : {}),
    ...(replacementDictionaries && changed(view.replacementDictionaries, replacementDictionaries)
      ? { replacementDictionaries }
      : {}),
    ...(transforms && changed(view.transforms, transforms) ? { transforms } : {}),
    ...(sourceRanks && Object.keys(changedRanks(view.sourceRanks, sourceRanks)).length > 0
      ? { sourcePriority: changedRanks(view.sourceRanks, sourceRanks) }
      : {}),
  };
  const tier = tierForEdits(edits);
  const dirty = tier !== null;

  async function publishEdits() {
    setPublishError(null);
    setPublished(null);
    setBlockingErrorIndex(null);
    if (!active.data) return;
    const yaml = applyEdits(active.data.yaml, edits);
    // Restated from what the editor showed at the moment of publishing: once
    // this lands, the active config IS the draft and the comparison is gone.
    const before = view.thresholds;
    const after = edits.thresholds;
    const histogram = distributions.data?.scores;
    const thresholdNote =
      before && after
        ? {
            change: thresholdChange(before, after),
            shift: histogram
              ? bandShift(
                  storedPairs(histogram),
                  histogramBands(histogram, after),
                  histogramBands(histogram, before),
                )
              : null,
          }
        : null;
    try {
      const draft = await createDraft.mutateAsync(yaml);
      const result = await publish.mutateAsync(draft.version);
      setPublished({
        version: result.version,
        tier: result.tier,
        jobs: result.jobs_enqueued,
        // `?? []` because an older backend sends no such field, and because
        // the empty list already means "no advice" either way.
        advisories: result.advisories ?? [],
        thresholds: thresholdNote,
      });
    } catch (error) {
      if (error instanceof BffRequestError) {
        // A validation pointer like /blocking/2/expr lands on the row it names.
        const pointer = error.error.pointer ?? "";
        const rowMatch = /^\/blocking\/(\d+)/.exec(pointer);
        if (rowMatch?.[1] !== undefined) setBlockingErrorIndex(Number(rowMatch[1]));
        setPublishError(`${error.message}${pointer ? ` (at ${pointer})` : ""}`);
      } else {
        setPublishError("publish failed");
      }
    }
  }

  function stageTemplate(templateEdits: StudioEdits) {
    if (templateEdits.thresholds) setThresholds(templateEdits.thresholds);
    if (templateEdits.survivorship) {
      setSurvivorship((current) => ({ ...(current ?? {}), ...templateEdits.survivorship }));
    }
    if (templateEdits.blocking) setBlocking(templateEdits.blocking);
    if (templateEdits.comparisons) {
      setComparisons((current) => ({ ...(current ?? {}), ...templateEdits.comparisons }));
    }
  }

  return (
    <div
      className="mx-auto flex w-full max-w-4xl min-w-0 flex-col gap-4 lg:gap-6"
      data-testid="config-studio"
    >
      <PageHeader
        title="Config studio"
        description="How records are compared, and which value wins when they disagree."
        actions={
          <>
            <span className="text-muted-foreground text-xs">
              active v{active.data.version} · tenant {view.tenant}
            </span>
            {isAdmin && (
              <Button
                disabled={!dirty || createDraft.isPending || publish.isPending}
                onClick={() => void publishEdits()}
                className="h-auto min-h-11 w-full whitespace-normal sm:w-auto lg:min-h-9"
                data-er-action="config.publish"
                data-testid="publish-button"
              >
                <Rocket />
                {createDraft.isPending || publish.isPending
                  ? "Publishing…"
                  : `Publish changes · ${TIER_COST_COPY[tier ?? "A"]}`}
              </Button>
            )}
          </>
        }
      />

      {publishError && (
        <p className="text-negative text-sm" role="alert" data-testid="publish-error">
          {publishError}
        </p>
      )}
      {published && (
        <Card className="border-positive/60" data-testid="publish-result">
          <CardContent className="flex flex-wrap items-center gap-2 p-3 text-sm">
            <Rocket className="text-positive size-4" />v{published.version} published (tier{" "}
            {published.tier ?? "—"}) — {published.jobs.length} job
            {published.jobs.length === 1 ? "" : "s"} enqueued.
            <Link
              href={`/${org}/${ds}/runs`}
              className="text-brand-ink font-medium underline-offset-4 hover:underline"
            >
              watch in Runs
            </Link>
          </CardContent>
          {published.jobs.length > 0 && (
            // Each job the publish queued, on its compact rail, with "watch →"
            // opening it into its run page (#1351).
            <CardContent className="flex flex-col gap-2 p-3 pt-0" data-testid="publish-jobs">
              {published.jobs.map((jobId) => (
                <PublishedJob key={jobId} org={org} ds={ds} jobId={jobId} />
              ))}
            </CardContent>
          )}
          {published.thresholds && (
            <CardContent
              className="flex flex-col gap-0.5 p-3 pt-0 text-xs"
              data-testid="publish-thresholds"
            >
              <p>{published.thresholds.change}</p>
              {published.thresholds.shift && (
                <p className="text-muted-foreground">{published.thresholds.shift}</p>
              )}
            </CardContent>
          )}
          {/* Advice, below the confirmation and never instead of it: the
              publish SUCCEEDED, and these are things the latest profile says
              about the config that is now live. A blocking rule on an empty
              column passes every validation there is and then reaches almost
              no pairs — which nothing in the product said until now, and which
              nobody connects to a config change an hour later. */}
          {published.advisories.length > 0 && (
            <CardContent className="flex flex-col gap-1 p-3 pt-0" data-testid="publish-advisories">
              <span className="text-muted-foreground text-[11px] tracking-wide uppercase">
                Worth knowing about this config — measured, not blocking
              </span>
              {published.advisories.map((advisory) => (
                <p key={advisory} className="text-xs">
                  {advisory}
                </p>
              ))}
              <Link
                href={`/${org}/${ds}/profile`}
                className="self-start text-[11px] underline underline-offset-2"
              >
                see the full profile
              </Link>
            </CardContent>
          )}
        </Card>
      )}

      {/* V7. Above the editors because it is where someone who does not yet
          know the vocabulary starts — and below the publish control, so it
          never reads as the thing that applies a change. It does not: a
          described change becomes a draft in the history card at the bottom. */}
      <ConfigAiPanel
        canDraft={isAdmin}
        instruction={aiInstruction}
        block={aiBlock}
        explanation={aiExplanation}
        draftSummary={aiSummary}
        declined={aiDeclined}
        drafting={draftFromProse.isPending}
        starting={starterConfig.isPending}
        explaining={explainRule.isPending}
        failure={aiFailure}
        onInstructionChange={setAiInstruction}
        onBlockChange={(value) => {
          setAiBlock(value);
          // The old explanation described the old block; leaving it on screen
          // under a new selection is the kind of wrong that looks right.
          setAiExplanation(null);
        }}
        onStarter={() => {
          setAiFailure(null);
          setAiSummary(null);
          setAiDeclined(null);
          starterConfig.mutate(undefined, {
            onSuccess: (result) => {
              setAiSummary(result.summary);
            },
            onError: (error) => {
              setAiFailure(
                error instanceof BffRequestError
                  ? error.message
                  : "could not propose a starting config",
              );
            },
          });
        }}
        onDraft={() => {
          setAiFailure(null);
          setAiSummary(null);
          setAiDeclined(null);
          draftFromProse.mutate(aiInstruction, {
            onSuccess: (result) => {
              if (result.drafted) setAiSummary(result.summary ?? "see the draft below");
              else setAiDeclined(result.reason ?? "the request was not clear enough");
            },
            onError: (error) => {
              setAiFailure(
                error instanceof BffRequestError ? error.message : "could not draft that change",
              );
            },
          });
        }}
        onExplain={() => {
          setAiFailure(null);
          setAiExplanation(null);
          // No `active.data` check: the early return above already narrowed it,
          // and eslint rightly calls the second one dead. The block guard is
          // real — `aiBlock` is a plain string from a <select>.
          if (!isExplainableBlock(aiBlock)) return;
          const rule = extractBlock(active.data.yaml, aiBlock);
          if (rule === null) {
            // Distinguished from a model failure: there is genuinely no such
            // rule, and asking about an absent block would get an answer.
            setAiFailure(`this config has no ${aiBlock} rules to explain`);
            return;
          }
          explainRule.mutate(
            { block: aiBlock, rule },
            {
              onSuccess: (result) => {
                setAiExplanation(result.explanation);
              },
              onError: (error) => {
                setAiFailure(
                  error instanceof BffRequestError ? error.message : "could not explain that rule",
                );
              },
            },
          );
        }}
      />

      {isAdmin && (
        <PromotePanel
          candidates={candidates}
          target={promoteTarget || (candidates[0] ?? "")}
          diff={promoteDiff}
          theirVersion={promoteTheirVersion}
          comparing={compareConfigs.isPending}
          importing={importConfig.isPending}
          note={promoteNote}
          failure={promoteFailure}
          onTargetChange={(value) => {
            setPromoteTarget(value);
            // The old diff described the old target; leaving it on screen under
            // a new selection is the kind of wrong that looks right.
            setPromoteDiff(null);
            setPromoteNote(null);
          }}
          onCompare={() => {
            setPromoteFailure(null);
            setPromoteNote(null);
            const against = promoteTarget || candidates[0];
            if (!against) return;
            compareConfigs.mutate(
              { against },
              {
                onSuccess: (result) => {
                  setPromoteDiff(result.diff);
                  setPromoteTheirVersion(result.their_version);
                },
                onError: (error) => {
                  setPromoteFailure(
                    error instanceof BffRequestError ? error.message : "could not compare",
                  );
                },
              },
            );
          }}
          onImport={() => {
            setPromoteFailure(null);
            setPromoteNote(null);
            const from = promoteTarget || candidates[0];
            if (!from) return;
            importConfig.mutate(
              { from },
              {
                onSuccess: (result) => {
                  setPromoteNote(
                    `Copied ${result.imported_from}'s config in as a draft — review it below before publishing.`,
                  );
                },
                onError: (error) => {
                  setPromoteFailure(
                    error instanceof BffRequestError ? error.message : "could not copy that config",
                  );
                },
              },
            );
          }}
        />
      )}

      {thresholds && (
        <Card data-testid="thresholds-card">
          <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
            <SectionTitle>Thresholds — the gray band is your review queue</SectionTitle>
          </CardHeader>
          <CardContent className="p-4 pt-2 lg:p-6 lg:pt-2">
            <ThresholdEditor
              histogram={distributions.data?.scores ?? []}
              pending={distributions.isPending}
              value={thresholds}
              published={view.thresholds ?? null}
              onChange={setThresholds}
              disabled={!isAdmin}
            />
          </CardContent>
        </Card>
      )}

      {replacementDictionaries && transforms && (
        <ReplacementDictionariesEditor
          dictionaries={replacementDictionaries}
          transforms={transforms}
          entityType={view.entityType}
          editable={isAdmin}
          busy={createDraft.isPending || publish.isPending}
          onDictionariesChange={setReplacementDictionaries}
          onTransformsChange={setTransforms}
        />
      )}

      {transforms && canSeeRawValues && (
        <TransformBuilder
          org={org}
          ds={ds}
          activeYaml={active.data.yaml}
          sourceColumns={view.sourceColumns}
          transforms={transforms}
          onChange={setTransforms}
          editable={isAdmin}
          initialSource={transformSource}
          initialAttribute={transformAttribute}
        />
      )}

      <Card data-testid="survivorship-card">
        <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
          <SectionTitle>Survivorship — which value wins each golden field</SectionTitle>
        </CardHeader>
        <CardContent className="grid gap-6 p-4 pt-2 lg:grid-cols-2 lg:p-6 lg:pt-2">
          <div className="flex min-w-0 flex-col gap-4">
            <SurvivorshipEditor
              chains={survivorship}
              onChange={(attribute, chain) => {
                setSurvivorship((current) => ({ ...(current ?? {}), [attribute]: chain }));
              }}
              disabled={!isAdmin}
            />
            {sourceRanks && (
              <SourceTrustEditor
                ranks={sourceRanks}
                onChange={setSourceRanks}
                disabled={!isAdmin}
              />
            )}
            {canPreview && (
              <SurvivorshipSuggestions
                suggestion={survivorshipSuggestion.data}
                pending={survivorshipSuggestion.isPending}
                failure={
                  survivorshipSuggestion.error instanceof BffRequestError
                    ? survivorshipSuggestion.error.message
                    : survivorshipSuggestion.error
                      ? "the suggestion could not be made"
                      : null
                }
                editable={isAdmin}
                chains={survivorship}
                ranks={sourceRanks}
                onAsk={() => {
                  survivorshipSuggestion.mutate(previewYaml);
                }}
                onAcceptRule={(attribute, chain) => {
                  setSurvivorship((current) => ({ ...(current ?? {}), [attribute]: chain }));
                }}
                onAcceptTrust={(ranks) => {
                  setSourceRanks((current) => ({ ...(current ?? {}), ...ranks }));
                }}
              />
            )}
          </div>
          {canPreview && (
            <div className="flex min-w-0 flex-col gap-2" data-testid="survivorship-preview-pane">
              <span className="text-muted-foreground text-[11px] tracking-wide uppercase">
                Your golden records under these rules
              </span>
              <SurvivorshipPreviewPanel
                preview={survivorshipPreview.data}
                pending={survivorshipPreview.isFetching}
                failure={
                  survivorshipPreview.error instanceof BffRequestError
                    ? survivorshipPreview.error.message
                    : survivorshipPreview.error
                      ? "the preview could not be computed"
                      : null
                }
              />
            </div>
          )}
        </CardContent>
      </Card>

      <Card data-testid="blocking-card">
        <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
          <SectionTitle>Blocking — which records even get compared</SectionTitle>
        </CardHeader>
        <CardContent className="p-4 pt-2 lg:p-6 lg:pt-2">
          {blocking && (
            <BlockingEditor
              rules={blocking}
              onChange={setBlocking}
              disabled={!isAdmin}
              errorIndex={blockingErrorIndex}
              derivedColumns={view.derivedColumns}
            />
          )}
          <div className="mt-4 border-t pt-4">
            <BlockingFunnel
              org={org}
              ds={ds}
              histogram={distributions.data?.scores}
              thresholds={view.thresholds ?? null}
            />
          </div>
        </CardContent>
      </Card>

      <Card data-testid="comparisons-card">
        <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
          <SectionTitle>Comparisons — how each field is scored</SectionTitle>
        </CardHeader>
        <CardContent className="p-4 pt-2 lg:p-6 lg:pt-2">
          {comparisons && (
            <ComparisonEditor
              comparisons={comparisons}
              onChange={(column, spec) => {
                setComparisons((current) => ({ ...(current ?? {}), [column]: spec }));
              }}
              disabled={!isAdmin}
            />
          )}
        </CardContent>
      </Card>

      <Card data-testid="templates-card">
        <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
          <SectionTitle>Templates — curated starting points</SectionTitle>
        </CardHeader>
        <CardContent className="grid gap-3 p-4 pt-2 lg:grid-cols-3 lg:p-6 lg:pt-2">
          {CONFIG_TEMPLATES.map((template) => (
            <div key={template.id} className="flex flex-col gap-2 rounded-md border p-3">
              <div className="flex items-center gap-2 text-sm font-medium">
                <LayoutTemplate className="text-muted-foreground size-4" />
                {template.name}
              </div>
              <p className="text-muted-foreground flex-1 text-xs">{template.description}</p>
              <Button
                size="sm"
                variant="outline"
                disabled={!isAdmin}
                onClick={() => {
                  stageTemplate(template.edits);
                }}
                data-testid={`stage-template-${template.id}`}
              >
                Stage in editor
              </Button>
            </div>
          ))}
          <p className="text-muted-foreground text-xs lg:col-span-3">
            Staging fills the editors above — nothing publishes until you do, and the diff is yours
            to read first.
          </p>
        </CardContent>
      </Card>

      <VersionHistory org={org} />
    </div>
  );
}

/**
 * One job a publish queued, on its compact rail, in whatever state it is in:
 * a queued or running job moves as its ledger is polled, and a finished one
 * stays, saying so ("All 3 steps done."), rather than vanishing from the card
 * that announced it. "watch →" opens it into its run page (#1351).
 */
function PublishedJob({ org, ds, jobId }: { org: string; ds: string; jobId: string }) {
  const job = useJob(org, ds, jobId);
  if (!job.data) return null;
  return (
    <RunMorph jobId={job.data.id}>
      <span className="flex min-w-0 items-center gap-3" data-testid="publish-job">
        <span className="w-28 shrink-0 truncate text-xs font-medium">
          {jobKindLabel(job.data.kind)}
        </span>
        <JobRail org={org} ds={ds} job={job.data} />
        <Link
          href={`/${org}/${ds}/runs/${job.data.id}`}
          {...runOpenLink(job.data.id)}
          className="text-muted-foreground shrink-0 text-xs hover:underline"
          data-testid="receipt-job"
        >
          watch →
        </Link>
      </span>
    </RunMorph>
  );
}
