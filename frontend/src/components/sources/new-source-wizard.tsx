"use client";

import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useQueryClient } from "@tanstack/react-query";
import {
  ArrowLeft,
  ArrowRight,
  CheckCircle2,
  Circle,
  CircleAlert,
  FileUp,
  Sparkles,
} from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { PageHeader } from "@/components/ui/page-header";
import { BffRequestError, bffFetch } from "@/lib/api/client";
import type { components } from "@/lib/api/schema";
import type { JobRow } from "@/lib/query/hooks";
import { queryKeys } from "@/lib/query/keys";
import { addSourceBlock } from "@/lib/domain/config";
import {
  canonicalAttributes,
  parseCsv,
  profileRows,
  type CanonicalAttribute,
  type ColumnProfile,
} from "@/lib/domain/csv-profile";
import { useActiveConfig, useCreateDraft, useOrgEntityType, usePublish } from "@/lib/query/config";
import { checkIntegrity, hasBlocker } from "@/lib/domain/integrity";
import { IntegrityPanel } from "./integrity-panel";
import { useSourceAnalysis, type SourceAnalysis } from "@/lib/query/source-analysis";
import { sampleOf } from "@/lib/source-analysis/sample";
import { AnalysisNotes, AnalysisSource, sure } from "./source-analysis";
import { useImportFile, useSources } from "@/lib/query/steward";
import { RunMorph, openRun } from "@/components/runs/run-morph";
import { useTour } from "@/components/tour/tour-provider";
import { SAMPLE_PATHS, SAMPLE_SOURCE_NAME } from "@/lib/tour/meridian-sample";
import { Working } from "@/components/ui/working";
import { useObservedChange } from "@/lib/use-motion";
import { cn } from "@/lib/utils";
import { useDatasetSlug } from "@/lib/use-dataset-slug";

const STEPS = ["Sample", "Profile", "Map", "Identity", "Review"] as const;

/** 256 MiB — the BFF's own cap, mirrored so the guard fires before any POST. */
const MAX_IMPORT_BYTES = 256 * 1024 * 1024;

/** The activation pipeline's phases, in order; retries re-enter at the failed one. */
/** A run id no job has, used only to load the run page's code ahead of time. */
const RUN_PAGE_PREFETCH = "prefetch";

/** `done` is after the last step: the sample's run was accepted and the page is leaving. */
type ActivationPhase = "draft" | "publish" | "upload" | "done";
const ACTIVATION_PHASES: ActivationPhase[] = ["draft", "publish", "upload", "done"];

type StepLook = "done" | "running" | "failed" | "waiting";

/** The activation card, named after the sample's run once there is one (`RunMorph`). */
function LandingMorph({ jobId, children }: { jobId: string | null; children: ReactNode }) {
  return jobId ? <RunMorph jobId={jobId}>{children}</RunMorph> : <>{children}</>;
}

/**
 * One activation step's mark, in a box that never changes size: hollow while
 * it waits, the house's working dots while its request is in flight, a check
 * that marks itself in when the request is seen to land, a cross on failure.
 * These are the browser's own requests, not a job, so their landing is the
 * thing to show.
 */
function ActivationMark({ look, step }: { look: StepLook; step: string }) {
  const seen = useObservedChange(look);
  return (
    <span className="flex size-4 shrink-0 items-center justify-center">
      <span
        key={seen}
        className={cn("flex", seen > 0 && look === "done" && "animate-mark-in")}
        data-testid={`activation-mark-${step}`}
        data-look={look}
      >
        {look === "done" ? (
          <CheckCircle2 className="text-positive size-4" />
        ) : look === "running" ? (
          <Working className="text-brand-ink" />
        ) : look === "failed" ? (
          <CircleAlert className="text-negative size-4" />
        ) : (
          <Circle className="text-muted-foreground size-4" />
        )}
      </span>
    </span>
  );
}

interface Activation {
  phase: ActivationPhase;
  running: boolean;
  error: string | null;
}

interface WizardState {
  fileName: string;
  file: File | null;
  columns: ColumnProfile[];
  rowCount: number;
  /** F2: the same 200 rows `profileRows` sampled, for the row-level checks. */
  sampledRows: string[][];
  header: string[];
  name: string;
  mapping: Partial<Record<CanonicalAttribute, string>>;
  idColumn: string;
  updatedAtColumn: string;
  dateFormat: string;
  priorityRank: number;
}

function describeError(cause: unknown, fallback: string): string {
  if (cause instanceof BffRequestError) {
    return `${cause.message}${cause.error.pointer ? ` (at ${cause.error.pointer})` : ""}`;
  }
  return cause instanceof Error ? cause.message : fallback;
}

/**
 * The guided new-source workthrough (design §5.5), steps 1–4 + 6. The sample
 * file is profiled in the browser and retained; "Activate & run" then chains
 * draft → publish (tier C: retrain + full rebuild enqueued) → upload of the
 * retained sample (incremental run enqueued behind them) and lands on the
 * import job so the user can watch their file cluster. "Save draft only"
 * remains the operator-review path. Step 5 (match preview) still needs the
 * engine's score-only mode and stays on the roadmap.
 */
export function NewSourceWizard({ org }: { org: string }) {
  const ds = useDatasetSlug();
  const router = useRouter();
  const queryClient = useQueryClient();
  const activeConfig = useActiveConfig(org, ds);
  const entityType = useOrgEntityType(org, ds);
  const [proposalType, setProposalType] = useState<"person" | "account" | null>(null);
  const canonical = canonicalAttributes(proposalType ?? entityType);
  const selection = useRef(0);
  const [readingHeader, setReadingHeader] = useState(false);
  const sources = useSources(org, ds);
  const createDraft = useCreateDraft(org, ds);
  const publish = usePublish(org, ds);
  const importFile = useImportFile(org, ds);
  const [step, setStep] = useState(0);
  const [rankTouched, setRankTouched] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [draftVersion, setDraftVersion] = useState<number | null>(null);
  // #1614: the analysis' answers land in `state` like any other suggestion;
  // these only carry what it SAID and why. Its key and change-time picks
  // replace the name heuristic's only until a person chooses one themselves.
  const analyse = useSourceAnalysis(org, ds);
  const [analysis, setAnalysis] = useState<SourceAnalysis | null>(null);
  const [aiNote, setAiNote] = useState<string | null>(null);
  const [aiReasons, setAiReasons] = useState<Record<string, string>>({});
  const [identityReasons, setIdentityReasons] = useState<{
    key?: string | undefined;
    updated?: string | undefined;
  }>({});
  const idTouched = useRef(false);
  const updatedTouched = useRef(false);
  const [activation, setActivation] = useState<Activation | null>(null);
  // The sample's run, once its upload is accepted. The activation card is
  // renamed after it and the run is marked as opening (`openRun`) before the
  // push, so the card opens into the run page's header (#1351) instead of
  // cutting to it.
  const [landing, setLanding] = useState<string | null>(null);
  // Steps enter when the reader moves between them, never on first load
  // (motion.md, "Seen while watching").
  // The activation card replaces the review step, which on a phone was read
  // scrolled down to its button: bring the card into view, at once, so the
  // reader sees the requests land, and so its morph into the run can pair.
  // React leaves out a view-transition pair that is off screen, and with the
  // card above the viewport no transition started at all (#1524).
  const activationRef = useRef<HTMLDivElement>(null);
  const activating = activation !== null;
  useEffect(() => {
    if (activating) activationRef.current?.scrollIntoView({ block: "start", behavior: "instant" });
  }, [activating]);
  const stepSeen = useObservedChange(step);
  const stepIn = stepSeen > 0 ? "animate-rise-in" : undefined;
  useEffect(() => {
    if (landing) {
      openRun(landing);
      router.push(`/${org}/${ds}/runs/${landing}`);
    }
  }, [landing, router, org, ds]);
  const [state, setState] = useState<WizardState>({
    fileName: "",
    file: null,
    columns: [],
    rowCount: 0,
    sampledRows: [],
    header: [],
    name: "",
    mapping: {},
    idColumn: "",
    updatedAtColumn: "",
    dateFormat: "%Y-%m-%d",
    priorityRank: 99,
  });

  const existingNames = useMemo(
    () => new Set((sources.data?.sources ?? []).map((source) => source.name)),
    [sources.data],
  );
  const usedRanks = useMemo(
    () =>
      new Set(
        (sources.data?.sources ?? [])
          .map((source) => source.priority_rank)
          .filter((rank): rank is number => rank !== null),
      ),
    [sources.data],
  );
  const nextFreeRank = useMemo(() => {
    let rank = 1;
    while (usedRanks.has(rank)) rank += 1;
    return rank;
  }, [usedRanks]);
  const columnNames = state.columns.map((column) => column.name);
  // F2. Recomputed as the mapping changes, so a column mapped to the wrong
  // place is reported the moment it is chosen rather than at upload.
  const findings = checkIntegrity({
    columns: state.columns,
    rowCount: state.rowCount,
    idColumn: state.idColumn,
    mapping: state.mapping,
    rows: state.sampledRows,
    header: state.header,
  });
  const blocked = hasBlocker(findings);

  // The sources query may resolve after the file was picked; keep the default
  // rank collision-free until the user takes it over.
  useEffect(() => {
    if (!rankTouched) {
      setState((current) =>
        current.priorityRank === nextFreeRank
          ? current
          : { ...current, priorityRank: nextFreeRank },
      );
    }
  }, [nextFreeRank, rankTouched]);

  /**
   * Analyse the sample (#1614): its record key, change time, the attributes
   * the name table left unmapped, whether its rows fit the dataset's grain,
   * and cleanup.
   *
   * Only statistics and value SHAPES are sent — `sampleOf` carries no value,
   * and er-server re-shapes the shapes before a model sees them. Every answer
   * lands where the person's own choice would, as a suggestion they confirm;
   * nothing they already chose is overwritten.
   */
  function analyseSample() {
    const fileSelection = selection.current;
    setAiNote(null);
    analyse.mutate(
      { sample: sampleOf(state.header, state.sampledRows) },
      {
        onSuccess: (result) => {
          if (fileSelection !== selection.current) return;
          setAnalysis(result);
          const fresh = result.mappings.filter(
            (suggestion) =>
              (canonical as readonly string[]).includes(suggestion.attribute) &&
              !state.mapping[suggestion.attribute as CanonicalAttribute],
          );
          const key = result.record_key[0];
          const updated = result.updated_at[0];
          setState((current) => {
            const mapping = { ...current.mapping };
            for (const suggestion of fresh) {
              const attribute = suggestion.attribute as CanonicalAttribute;
              // A person may have mapped this while the request was in flight,
              // and their choice outranks the analysis'.
              if (!mapping[attribute]) mapping[attribute] = suggestion.column;
            }
            return {
              ...current,
              mapping,
              idColumn: key && !idTouched.current ? key.column : current.idColumn,
              updatedAtColumn:
                updated && !updatedTouched.current ? updated.column : current.updatedAtColumn,
            };
          });
          setAiReasons((current) => {
            const next = { ...current };
            for (const suggestion of fresh) next[suggestion.attribute] = suggestion.reason;
            return next;
          });
          setIdentityReasons({
            ...(key && !idTouched.current
              ? { key: `${key.reason} (${sure(key.confidence)})` }
              : {}),
            ...(updated && !updatedTouched.current
              ? { updated: `${updated.reason} (${sure(updated.confidence)})` }
              : {}),
          });
          if (result.ai_status !== "answered") {
            setAiNote(result.ai_detail ?? "the statistics alone suggested these");
          } else if (fresh.length === 0 && !key && !updated) {
            // Distinguished from a failure: the analysis prefers omission to a
            // guess, so "nothing confident to add" is a real answer.
            setAiNote("nothing it was confident about — map the rest yourself");
          } else {
            setAiNote(`filled ${String(fresh.length)} — check each before continuing`);
          }
        },
        onError: (error) => {
          if (fileSelection !== selection.current) return;
          setAiNote(
            error instanceof BffRequestError ? error.message : "could not analyse the sample",
          );
        },
      },
    );
  }

  // The founder tour (#1406) offers its bundled sample in place of a file of
  // the founder's own. Only while that tour runs: the sample is fictional, and
  // a button that loads it has no business in an ordinary dataset.
  const tour = useTour();
  const offerSample = tour?.active?.tourId === "founder";
  const [loadingSample, setLoadingSample] = useState(false);

  async function loadSample() {
    setError(null);
    setLoadingSample(true);
    const chosen = ++selection.current;
    setReadingHeader(false);
    try {
      const response = await fetch(SAMPLE_PATHS[entityType]);
      if (!response.ok) throw new Error(String(response.status));
      const text = await response.text();
      if (chosen === selection.current)
        await onFile(new File([text], `${SAMPLE_SOURCE_NAME}.csv`, { type: "text/csv" }), chosen);
    } catch {
      if (chosen === selection.current)
        setError("the sample file did not load — try again, or upload a CSV of your own");
    } finally {
      setLoadingSample(false);
    }
  }

  async function onFile(file: File, chosen: number) {
    setError(null);
    setReadingHeader(true);
    let text: string;
    try {
      text = await file.text();
    } catch {
      if (chosen === selection.current) {
        setReadingHeader(false);
        setError("This file could not be read. Choose it again.");
      }
      return;
    }
    if (chosen !== selection.current) return;
    const sampled = parseCsv(text);
    const { columns, rowCount } = profileRows(sampled);
    if (columns.length === 0) {
      setReadingHeader(false);
      setError("that file has no header row — a CSV with column names is required");
      return;
    }
    let proposal: components["schemas"]["SourceMappingProposal"] | null = null;
    try {
      proposal = await bffFetch(`/api/orgs/${org}/datasets/${ds}/sources/mapping`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ columns: columns.map((column) => column.name) }),
        signal: AbortSignal.timeout(5000),
      });
    } catch {
      if (chosen === selection.current)
        setError("Column suggestions are unavailable. You can still map this file by hand.");
    }
    if (chosen !== selection.current) return;
    setReadingHeader(false);
    setProposalType(
      proposal?.entity_type === "account" || proposal?.entity_type === "person"
        ? proposal.entity_type
        : null,
    );
    setAnalysis(null);
    setAiNote(null);
    setAiReasons({});
    setIdentityReasons({});
    idTouched.current = false;
    updatedTouched.current = false;
    setState((current) => ({
      ...current,
      fileName: file.name,
      file,
      columns,
      rowCount,
      sampledRows: sampled.slice(1),
      header: sampled[0] ?? [],
      name: file.name
        .replace(/\.csv$/i, "")
        .replaceAll(/[^a-z0-9_]/gi, "_")
        .toLowerCase(),
      mapping: proposal?.columns ?? {},
      idColumn: proposal?.record_id_column ?? "",
      updatedAtColumn: proposal?.updated_at_column ?? "",
      priorityRank: nextFreeRank,
    }));
    setStep(1);
  }

  function sourceBlock(): Record<string, unknown> {
    const columns: Record<string, string> = {};
    for (const [attribute, column] of Object.entries(state.mapping)) {
      if (column) columns[attribute] = column;
    }
    return {
      adapter: "csv",
      priority_rank: state.priorityRank,
      record_id_column: state.idColumn,
      updated_at_column: state.updatedAtColumn,
      date_format: state.dateFormat,
      columns,
    };
  }

  /**
   * Why the active config is missing, in the operator's words. The new source
   * block is *appended* to the active config, so there is nothing to build a
   * draft from until that read lands — and both entry points used to `return`
   * silently here, which left the activation panel spinning on "Create draft"
   * with no error shown and no request ever sent. That is the stuck state
   * `grow-your-data.spec.ts` saw as a 120s `waitForURL` timeout.
   */
  function missingBaseConfig(): string {
    return activeConfig.isError
      ? describeError(activeConfig.error, "the org's active config could not be read")
      : "the org's active config has not finished loading — retry in a moment";
  }

  async function saveDraft() {
    setError(null);
    if (!activeConfig.data) {
      setError(missingBaseConfig());
      return;
    }
    try {
      const yaml = addSourceBlock(activeConfig.data.yaml, state.name, sourceBlock());
      const draft = await createDraft.mutateAsync(yaml);
      setDraftVersion(draft.version);
    } catch (cause) {
      setError(describeError(cause, "draft creation failed"));
    }
  }

  /** The activate pipeline, re-enterable at the phase a retry names. */
  async function activate(from: ActivationPhase = "draft") {
    setError(null);
    // Load the run page's code while the requests below are in flight. The
    // morph into it pairs only if that page renders its header in the
    // navigation's first commit; a page whose code is not loaded yet suspends
    // first, and no pair forms (Next, "Designing view transitions"). A watch
    // <Link> has this done by its viewport prefetch; a pushed route does not.
    // The page's code is the same for every run, so a placeholder id loads it
    // before the real one exists. It raises the share of loaded runs that
    // pair; it does not make the morph certain (see motion.md).
    router.prefetch(`/${org}/${ds}/runs/${RUN_PAGE_PREFETCH}`);
    let version = draftVersion;
    if (from === "draft") {
      setActivation({ phase: "draft", running: true, error: null });
      if (!activeConfig.data) {
        setActivation({ phase: "draft", running: false, error: missingBaseConfig() });
        return;
      }
      try {
        const yaml = addSourceBlock(activeConfig.data.yaml, state.name, sourceBlock());
        version = (await createDraft.mutateAsync(yaml)).version;
        setDraftVersion(version);
      } catch (cause) {
        setActivation({
          phase: "draft",
          running: false,
          error: describeError(cause, "draft creation failed"),
        });
        return;
      }
    }
    if (from === "draft" || from === "publish") {
      setActivation({ phase: "publish", running: true, error: null });
      if (version === null) {
        setActivation({
          phase: "publish",
          running: false,
          error: "no draft version to publish — create the draft again",
        });
        return;
      }
      try {
        await publish.mutateAsync(version);
      } catch (cause) {
        setActivation({
          phase: "publish",
          running: false,
          error: describeError(cause, "publish failed"),
        });
        return;
      }
    }
    setActivation({ phase: "upload", running: true, error: null });
    if (!state.file) {
      setActivation({
        phase: "upload",
        running: false,
        error: "the sample file is no longer held in the browser — import it from the Sources page",
      });
      return;
    }
    try {
      const result = await importFile.mutateAsync({ source: state.name, file: state.file });
      setActivation({ phase: "done", running: false, error: null });
      // A watch <Link> has prefetched its run by the time it is clicked; a
      // pushed route has not, so ask for it while the row is read.
      router.prefetch(`/${org}/${ds}/runs/${result.job.id}`);
      // Hold the run's row before leaving, so its page renders its header in
      // the navigation's first commit: that is what pairs the morph (#1351).
      // A failed read only costs the morph, never the navigation.
      await queryClient
        .query({
          queryKey: queryKeys.job(org, ds, result.job.id),
          queryFn: () => bffFetch<JobRow>(`/api/orgs/${org}/datasets/${ds}/jobs/${result.job.id}`),
        })
        .catch(() => undefined);
      setLanding(result.job.id);
    } catch (cause) {
      setActivation({
        phase: "upload",
        running: false,
        error: describeError(cause, "the sample upload failed"),
      });
    }
  }

  if (activation !== null) {
    const phaseIndex = ACTIVATION_PHASES.indexOf(activation.phase);
    const rows: { key: ActivationPhase; label: string }[] = [
      {
        key: "draft",
        label:
          draftVersion !== null ? `Draft config v${String(draftVersion)} created` : "Create draft",
      },
      { key: "publish", label: "Publish — retrain + full rebuild queued" },
      { key: "upload", label: `Upload ${state.fileName} — incremental run queued behind them` },
    ];
    return (
      <div
        ref={activationRef}
        className="mx-auto flex w-full max-w-xl min-w-0 flex-col gap-4"
        data-testid="wizard-activate"
        data-tour="source-wizard"
      >
        <LandingMorph jobId={landing}>
          <Card>
            <CardHeader>
              <CardTitle className="text-lg">Activating {state.name}</CardTitle>
              <CardDescription>
                The queue runs these in order: retrain, full rebuild, then your sample file's own
                run — you land on that run to watch it.
              </CardDescription>
            </CardHeader>
            <CardContent className="flex flex-col gap-3 text-sm">
              {rows.map((row, index) => (
                <div key={row.key} className="flex items-center gap-2">
                  <ActivationMark
                    step={row.key}
                    look={
                      index < phaseIndex
                        ? "done"
                        : index === phaseIndex && activation.running
                          ? "running"
                          : index === phaseIndex && activation.error
                            ? "failed"
                            : "waiting"
                    }
                  />
                  <span className={index === phaseIndex ? "font-medium" : ""}>{row.label}</span>
                </div>
              ))}
              {landing && (
                <p className="text-muted-foreground animate-rise-in text-xs" role="status">
                  Opening the sample&apos;s run…
                </p>
              )}
              {activation.error && (
                <div
                  className="flex flex-col gap-2 pt-1"
                  role="alert"
                  data-testid="activation-error"
                >
                  <p className="text-negative">{activation.error}</p>
                  {activation.phase === "publish" ? (
                    <div className="flex gap-2">
                      <Button
                        size="sm"
                        onClick={() => void activate("publish")}
                        data-testid="activation-retry"
                      >
                        Retry publish
                      </Button>
                      <Button
                        size="sm"
                        variant="outline"
                        onClick={() => {
                          setActivation(null);
                        }}
                      >
                        Keep as draft
                      </Button>
                    </div>
                  ) : activation.phase === "upload" ? (
                    <>
                      <p className="text-muted-foreground text-xs">
                        {state.name} is live and the rebuild is queued — only the sample upload
                        failed. Retry it, or import the file any time from the Sources page.
                      </p>
                      <div className="flex gap-2">
                        <Button
                          size="sm"
                          onClick={() => void activate("upload")}
                          data-testid="activation-retry"
                        >
                          Retry upload
                        </Button>
                        <Button size="sm" variant="outline" asChild>
                          <Link href={`/${org}/${ds}/sources`}>Go to sources</Link>
                        </Button>
                      </div>
                    </>
                  ) : (
                    <div className="flex gap-2">
                      <Button
                        size="sm"
                        onClick={() => void activate("draft")}
                        data-testid="activation-retry"
                      >
                        Retry
                      </Button>
                      <Button
                        size="sm"
                        variant="outline"
                        onClick={() => {
                          setActivation(null);
                        }}
                      >
                        Back to review
                      </Button>
                    </div>
                  )}
                </div>
              )}
            </CardContent>
          </Card>
        </LandingMorph>
      </div>
    );
  }

  if (draftVersion !== null) {
    return (
      <div
        className="mx-auto flex w-full max-w-xl min-w-0 flex-col gap-4"
        data-testid="wizard-done"
      >
        <Card>
          <CardHeader>
            <CardTitle className="flex items-center gap-2 text-lg">
              <CheckCircle2 className="text-foreground size-5" />
              {state.name} — draft saved for review
            </CardTitle>
            <CardDescription>
              Draft config v{draftVersion} holds the new source. Publishing it activates the source
              — the staging layer picks up any published source automatically.
            </CardDescription>
          </CardHeader>
          <CardContent className="flex flex-col gap-2 text-sm">
            <p>
              Publish from <strong>Settings → Config</strong> when ready, then import a file from
              the Sources page to run the pipeline over it.
            </p>
            <p className="text-muted-foreground">
              Once records have landed, <strong>Duplicates → Match preview</strong> dry-runs the
              model over them and shows what it would merge and what it would send to review,
              writing nothing. Your mapping is saved — nothing to redo.
            </p>
          </CardContent>
        </Card>
        <Button variant="outline" asChild>
          <Link href={`/${org}/${ds}/sources`}>Back to sources</Link>
        </Button>
      </div>
    );
  }

  return (
    <div
      className="mx-auto flex w-full max-w-2xl min-w-0 flex-col gap-4"
      data-testid="new-source-wizard"
      data-tour="source-wizard"
    >
      <div>
        <Link
          href={`/${org}/${ds}/sources`}
          className="text-muted-foreground mb-2 inline-flex items-center gap-1 text-sm hover:underline"
        >
          <ArrowLeft className="size-3.5" /> Sources
        </Link>
        <PageHeader title="New source" />
      </div>

      <ol className="flex flex-wrap gap-2 text-xs" aria-label="Wizard steps">
        {STEPS.map((label, index) => (
          <li
            key={label}
            // The pill changes plane twice as the wizard advances (muted →
            // primary → secondary). Easing the change is what makes it read as
            // *this* step handing off to the next, rather than as three
            // unrelated pills repainting at once.
            className={cn(
              "ease-emphasized flex items-center gap-1 rounded-full px-2.5 py-1 transition-colors duration-(--duration-fast)",
              index === step
                ? "bg-primary text-primary-foreground"
                : index < step
                  ? "bg-secondary text-secondary-foreground"
                  : "bg-muted text-muted-foreground",
            )}
          >
            {index < step && <CheckCircle2 className="animate-mark-in size-3" />}
            {label}
          </li>
        ))}
      </ol>

      {error && (
        <p className="text-negative text-sm" role="alert" data-testid="wizard-error">
          {error}
        </p>
      )}

      {/* Each step panel mounts fresh when `step` changes, so a single
       * entrance class on each Card is the whole transition — no wrapper, no
       * exit state, and `prefers-reduced-motion` is covered by the global
       * clamp. The panel arrives while the breadcrumb above it recolours,
       * which together read as one move forward. */}
      {step === 0 && (
        <Card className={stepIn}>
          <CardContent className="flex flex-col items-center gap-3 p-10 text-center">
            <FileUp className="text-muted-foreground size-8" />
            <p className="text-sm font-medium">Upload a sample of the new source</p>
            <p className="text-muted-foreground text-sm">
              Your workspace uses the column names to suggest a mapping. Sample rows stay in your
              browser.
            </p>
            <input
              type="file"
              accept=".csv,text/csv"
              // The prose above describes the step, but a bare file input has
              // no programmatic name of its own (the second #767 violation).
              aria-label="Sample CSV of the new source"
              data-testid="wizard-file"
              onChange={(event) => {
                const file = event.target.files?.item(0);
                if (file) void onFile(file, ++selection.current);
              }}
              className="text-sm"
            />
            {readingHeader && <p role="status">Reading column names…</p>}
            {offerSample && (
              <Button
                variant="outline"
                data-testid="wizard-use-sample"
                disabled={loadingSample}
                onClick={() => {
                  void loadSample();
                }}
              >
                {loadingSample ? "Loading the sample…" : "Use our sample file"}
              </Button>
            )}
          </CardContent>
        </Card>
      )}

      {step === 1 && (
        <Card className={stepIn} data-testid="wizard-profile">
          <CardHeader className="p-4 pb-1">
            <CardTitle className="text-base">
              {state.fileName} — {state.rowCount} sample rows, {state.columns.length} columns
            </CardTitle>
          </CardHeader>
          <CardContent className="overflow-x-auto p-4 pt-2">
            <table className="w-full min-w-[28rem] text-sm">
              <thead>
                <tr className="text-muted-foreground border-b text-left text-xs uppercase">
                  <th className="py-1.5 pr-4 font-medium">Column</th>
                  <th className="py-1.5 pr-4 font-medium">Filled</th>
                  <th className="py-1.5 font-medium">Samples</th>
                </tr>
              </thead>
              <tbody>
                {state.columns.map((column) => (
                  <tr key={column.name} className="border-b last:border-0">
                    <td className="py-1.5 pr-4 font-mono text-xs">{column.name}</td>
                    <td className="py-1.5 pr-4 tabular-nums">
                      {(column.fillRate * 100).toFixed(0)}%
                    </td>
                    <td className="text-muted-foreground max-w-64 truncate py-1.5 text-xs">
                      {column.samples.join(" · ")}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
            {/* Where the real profile lives, and the honest limits of this one.
             *
             * The distinction is load-bearing in both directions. This table is
             * the first 200 rows counted in the browser, which is why the step
             * above can promise the file is not uploaded yet — and why a fill
             * rate here is a sample statistic that a wider corpus can
             * contradict. The full profile measures every row, but only once
             * the file has actually landed, which is a different moment and a
             * different privacy position.
             *
             * It names tier 1's contents specifically rather than saying "a
             * full profile": blocking cost is tier 2 and is NOT automatic, so
             * promising it here would promise something no import performs. */}
            <p className="text-muted-foreground mt-3 text-xs" data-testid="wizard-profile-pointer">
              Counted in your browser, from the sample above — so a fill rate here is what this
              sample shows, not what the source holds. Once this source has imported, every row of
              the delivery is profiled automatically (exact distinct counts, value distributions,
              placeholder detection) under{" "}
              <Link href={`/${org}/${ds}/profile`} className="underline">
                Profile
              </Link>
              , where you can also run the deeper tier that measures what each column would cost as
              a blocking key.
            </p>
          </CardContent>
        </Card>
      )}

      {step === 2 && (
        <Card className={stepIn} data-testid="wizard-map">
          <CardHeader className="p-4 pb-1">
            <CardTitle className="text-base">Map columns to canonical attributes</CardTitle>
            <CardDescription>
              The engine needs every canonical attribute mapped; extra columns are kept as metadata
              — nothing in your file is dropped.
            </CardDescription>
          </CardHeader>
          <CardContent className="flex flex-col gap-3 p-4 pt-2">
            {/* #1614. Offered on every file, not only one with gaps: besides
                the mapping it proposes the record key and change time and
                checks the rows against the dataset's grain. */}
            <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
              <Button
                variant="outline"
                size="sm"
                disabled={analyse.isPending}
                onClick={analyseSample}
                data-testid="wizard-ai-map"
              >
                <Sparkles className="size-3.5" aria-hidden />
                {analyse.isPending ? "Analysing…" : "Suggest from the sample"}
              </Button>
              <span className="text-muted-foreground text-xs" data-testid="wizard-ai-privacy">
                Sends column names, fill rates and value <em>shapes</em> (<code>aaa@aaa.aaa</code>)
                — never your data.
              </span>
              {aiNote !== null && (
                <span className="text-muted-foreground text-xs" data-testid="wizard-ai-note">
                  {aiNote}
                </span>
              )}
            </div>
            <div className="grid gap-3 sm:grid-cols-2">
              {canonical.map((attribute) => (
                <label key={attribute} className="flex flex-col gap-1 text-sm">
                  <span className="font-medium">{attribute}</span>
                  <select
                    value={state.mapping[attribute] ?? ""}
                    data-testid={`map-${attribute}`}
                    onChange={(event) => {
                      setState((current) => ({
                        ...current,
                        mapping: {
                          ...current.mapping,
                          [attribute]: event.target.value || undefined,
                        },
                      }));
                    }}
                    className="border-input bg-background h-9 rounded-md border px-2 text-sm"
                  >
                    <option value="">— not present —</option>
                    {columnNames.map((name) => (
                      <option key={name} value={name}>
                        {name}
                      </option>
                    ))}
                  </select>
                  {aiReasons[attribute] !== undefined && (
                    <span
                      className="text-muted-foreground text-xs"
                      data-testid={`why-${attribute}`}
                    >
                      Suggested: {aiReasons[attribute]}
                    </span>
                  )}
                </label>
              ))}
            </div>
            {analysis && (
              <div className="flex flex-col gap-3" data-testid="wizard-analysis">
                <AnalysisSource analysis={analysis} />
                <AnalysisNotes analysis={analysis} />
              </div>
            )}
          </CardContent>
        </Card>
      )}

      {step === 3 && state.columns.length > 0 && (
        <Card className={stepIn} data-testid="wizard-integrity">
          <CardHeader className="p-4 pb-1">
            <CardTitle className="text-base">File check</CardTitle>
            <CardDescription>
              Checked here, before anything uploads — the file is still in your browser.
            </CardDescription>
          </CardHeader>
          <CardContent className="p-4 pt-2">
            <IntegrityPanel findings={findings} />
          </CardContent>
        </Card>
      )}

      {step === 3 && (
        <Card className={stepIn} data-testid="wizard-identity">
          <CardHeader className="p-4 pb-1">
            <CardTitle className="text-base">Identity & ordering</CardTitle>
          </CardHeader>
          <CardContent className="grid gap-4 p-4 pt-2 sm:grid-cols-2">
            <label className="flex flex-col gap-1 text-sm">
              <span className="font-medium">Source name</span>
              <Input
                value={state.name}
                data-testid="wizard-name"
                onChange={(event) => {
                  setState((current) => ({
                    ...current,
                    name: event.target.value.toLowerCase(),
                  }));
                }}
              />
              {existingNames.has(state.name) && (
                <span className="text-negative text-xs">a source with this name exists</span>
              )}
            </label>
            <label className="flex flex-col gap-1 text-sm">
              <span className="font-medium">Record id column</span>
              <select
                value={state.idColumn}
                data-testid="wizard-id-column"
                onChange={(event) => {
                  idTouched.current = true;
                  setIdentityReasons((current) => ({ ...current, key: undefined }));
                  setState((current) => ({ ...current, idColumn: event.target.value }));
                }}
                className="border-input bg-background h-9 rounded-md border px-2 text-sm"
              >
                <option value="">— choose —</option>
                {columnNames.map((name) => (
                  <option key={name} value={name}>
                    {name}
                  </option>
                ))}
              </select>
              {identityReasons.key !== undefined && (
                <span className="text-muted-foreground text-xs" data-testid="why-id-column">
                  Suggested: {identityReasons.key}
                </span>
              )}
            </label>
            <label className="flex flex-col gap-1 text-sm">
              <span className="font-medium">Updated-at column</span>
              <select
                value={state.updatedAtColumn}
                data-testid="wizard-updated-column"
                onChange={(event) => {
                  updatedTouched.current = true;
                  setIdentityReasons((current) => ({ ...current, updated: undefined }));
                  setState((current) => ({ ...current, updatedAtColumn: event.target.value }));
                }}
                className="border-input bg-background h-9 rounded-md border px-2 text-sm"
              >
                <option value="">— choose —</option>
                {columnNames.map((name) => (
                  <option key={name} value={name}>
                    {name}
                  </option>
                ))}
              </select>
              {identityReasons.updated !== undefined && (
                <span className="text-muted-foreground text-xs" data-testid="why-updated-column">
                  Suggested: {identityReasons.updated}
                </span>
              )}
            </label>
            <label className="flex flex-col gap-1 text-sm">
              <span className="font-medium">Survivorship priority rank</span>
              <Input
                type="number"
                min={1}
                value={state.priorityRank}
                data-testid="wizard-priority"
                onChange={(event) => {
                  setRankTouched(true);
                  setState((current) => ({
                    ...current,
                    priorityRank: Number(event.target.value),
                  }));
                }}
              />
              {usedRanks.has(state.priorityRank) && (
                <span className="text-negative text-xs">
                  rank {state.priorityRank} is taken — ranks must be unique across sources
                </span>
              )}
              <span className="text-muted-foreground text-xs">
                1 = most trusted; existing:{" "}
                {(sources.data?.sources ?? [])
                  .map((source) => `${source.name}=${String(source.priority_rank ?? "?")}`)
                  .join(", ")}
              </span>
            </label>
          </CardContent>
        </Card>
      )}

      {step === 4 && (
        <Card className={stepIn} data-testid="wizard-review">
          <CardHeader className="p-4 pb-1">
            <CardTitle className="text-base">Review — this becomes config YAML</CardTitle>
            <CardDescription>
              "Activate & run" publishes this config, uploads {state.fileName || "your sample"}, and
              queues the pipeline so you can watch the data cluster. "Save draft only" leaves a
              draft for an admin to publish from Settings → Config instead.
            </CardDescription>
          </CardHeader>
          <CardContent className="p-4 pt-2">
            <pre className="bg-muted max-h-72 overflow-auto rounded-md p-3 font-mono text-xs">
              {`sources:\n  ${state.name}:\n    adapter: csv\n    priority_rank: ${String(state.priorityRank)}\n    record_id_column: ${state.idColumn}\n    updated_at_column: ${state.updatedAtColumn}\n    date_format: "${state.dateFormat}"\n    columns:\n${Object.entries(
                state.mapping,
              )
                .filter(([, column]) => column)
                .map(([attribute, column]) => `      ${attribute}: ${column}`)
                .join("\n")}`}
            </pre>
          </CardContent>
        </Card>
      )}

      <div className="flex justify-between">
        <Button
          variant="outline"
          disabled={step === 0}
          onClick={() => {
            setStep((current) => Math.max(0, current - 1));
          }}
        >
          <ArrowLeft /> Back
        </Button>
        {step < STEPS.length - 1 ? (
          <Button
            disabled={
              step === 0 ||
              (step === 2 && canonical.some((attribute) => !state.mapping[attribute])) ||
              (step === 3 &&
                (!state.name ||
                  !state.idColumn ||
                  !state.updatedAtColumn ||
                  usedRanks.has(state.priorityRank) ||
                  existingNames.has(state.name) ||
                  // F2: a blocker means ingestion would fail or silently
                  // corrupt — a duplicate record id collapses two rows into
                  // one with no error anywhere. Warnings do not stop anyone.
                  blocked))
            }
            data-testid="wizard-next"
            onClick={() => {
              setStep((current) => current + 1);
            }}
          >
            Next <ArrowRight />
          </Button>
        ) : (
          <div className="flex flex-col items-end gap-1.5">
            <div className="flex gap-2">
              <Button
                variant="outline"
                disabled={createDraft.isPending || !activeConfig.data}
                data-testid="wizard-commit"
                onClick={() => void saveDraft()}
              >
                {createDraft.isPending ? "Saving…" : "Save draft only"}
              </Button>
              {/*
                Both actions append to the active config, so neither can start
                before that read lands — gating here makes the stuck state
                above unreachable rather than merely legible, and a click
                arriving mid-flight waits for the button instead of no-opping.
              */}
              <Button
                disabled={
                  createDraft.isPending ||
                  !activeConfig.data ||
                  state.file === null ||
                  state.file.size > MAX_IMPORT_BYTES
                }
                data-testid="wizard-activate-run"
                onClick={() => void activate()}
              >
                Activate & run
              </Button>
            </div>
            {!activeConfig.data && (
              <p className="text-muted-foreground text-xs" data-testid="wizard-blocked-reason">
                {activeConfig.isError
                  ? "The org's active config could not be read, so there is no base to add this source to."
                  : "Reading the org's active config — this source is added to it."}
              </p>
            )}
            {state.file !== null && state.file.size > MAX_IMPORT_BYTES && (
              <p className="text-muted-foreground text-xs">
                {state.fileName} is over the 256 MiB import cap — save the draft and sync the file
                into the drop dir instead.
              </p>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
