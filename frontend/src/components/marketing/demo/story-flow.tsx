"use client";

import Link from "next/link";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { ArrowDown, Database, Pause, Play, ScanSearch } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import { Text } from "./vendor";
import { FlowTransmission, type FlowSurface } from "./flow-transmission";
import { VolumeControl } from "./volume-control";
import { FlowPath, useFlowMotion } from "./flow-motion";
import { MarkCollapse } from "./mark-collapse";
import { RECORD_STATES, RecordMark, STAGE_KEY, type RecordState } from "./record-marks";
import { sourceWire, type Box } from "./trail-path";
import {
  CUSTOM_SOURCES,
  DEMO_DATASETS,
  GRAIN_LABEL,
  SOURCE_NAMES,
  packetCount,
} from "./story-model";
import { SourceLogo, sourceBrand, type SourceName } from "./source-logo";
import { DedupeStage } from "../scene/dedupe-stage";
import { ScrollScene } from "../scene/scroll-scene";
import { PageMorph } from "../cut";
import "./vendor/index.css";
import "./flow-demo.css";

type Wire = { id: string; d: string; source: string; passage: string; surface: FlowSurface };
/** What the records on a wire look like: the stage shape, and what it carries. */
type WireMarks = { kind: RecordState; sources?: readonly SourceName[]; ticks?: number };

/** Each panel owns its animation visibility. Nodes supply the geometry, so a
 * source change or a text-size change cannot leave a wire at an old position.
 * A node marked `data-port` is a source button: its wire starts at the middle
 * of its bottom edge and threads the gaps between the other buttons
 * (trail-path.ts). */
function TrailDiagram({
  edges,
  paused,
  count,
  children,
  name,
  marks,
}: {
  edges: [string, string][];
  paused: boolean;
  count: number;
  children: ReactNode;
  name: string;
  marks: (from: string) => WireMarks;
}) {
  const host = useRef<HTMLDivElement>(null);
  const [wires, setWires] = useState<Wire[]>([]);
  const edgeKey = JSON.stringify(edges);
  const { ready, reduced } = useFlowMotion(
    host,
    paused,
    `${String(count)}-${wires.map((w) => w.d + w.passage).join("|")}`,
  );
  useEffect(() => {
    const root = host.current;
    if (!root) return;
    const measure = () => {
      const bounds = root.getBoundingClientRect();
      const box = (element: Element): Box => {
        const r = element.getBoundingClientRect();
        return {
          left: r.left - bounds.x,
          top: r.top - bounds.y,
          right: r.right - bounds.x,
          bottom: r.bottom - bounds.y,
        };
      };
      const ports = new Map(
        Array.from(root.querySelectorAll("[data-port]"), (port) => [port, box(port)]),
      );
      const pairs = JSON.parse(edgeKey) as [string, string][];
      const next: Wire[] = [];
      for (const [from, to] of pairs) {
        const start = root.querySelector(`[data-node="${from}"]`);
        const a = start?.getBoundingClientRect();
        const b = root.querySelector(`[data-node="${to}"]`)?.getBoundingClientRect();
        if (!start || !a || !b) continue;
        const x1 = a.x + a.width / 2 - bounds.x,
          y1 = a.bottom - bounds.y;
        const x2 = b.x + b.width / 2 - bounds.x,
          y2 = b.top - bounds.y;
        const mid = (y1 + y2) / 2;
        const port = ports.get(start);
        const target = { left: b.left - bounds.x, top: y2, right: b.right - bounds.x, bottom: 0 };
        next.push({
          id: `${from}-${to}`,
          source: from,
          passage: ` V${String(b.bottom - bounds.y)}`,
          surface: { x: b.x - bounds.x, y: b.y - bounds.y, width: b.width, height: b.height },
          d: port
            ? sourceWire(port, [...ports.values()], target)
            : `M${String(x1)} ${String(y1)} C${String(x1)} ${String(mid)} ${String(x2)} ${String(mid)} ${String(x2)} ${String(y2)}`,
        });
      }
      setWires((previous) => (JSON.stringify(previous) === JSON.stringify(next) ? previous : next));
    };
    const observer = new ResizeObserver(measure);
    observer.observe(root);
    root.querySelectorAll("[data-node]").forEach((node) => {
      observer.observe(node);
    });
    window.addEventListener("resize", measure);
    measure();
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [edgeKey]);
  return (
    <div
      ref={host}
      className={`trail-diagram dz-demo trail-${name}`}
      data-testid={`trail-${name}`}
      data-still={!ready || reduced}
    >
      <div className="story-wires" aria-hidden="true">
        {wires.map((w) => (
          <FlowPath
            html
            key={w.id}
            source={w.source}
            d={w.d}
            passage={w.passage}
            count={count}
            duration={6000}
            start={0}
            travel={0.98}
            {...marks(w.source)}
          />
        ))}
      </div>
      {children}
      <FlowTransmission
        wires={wires.map((w) => ({ id: w.id, d: w.d + w.passage, surface: w.surface }))}
        count={count}
        duration={6000}
      />
    </div>
  );
}

function TrailNext({ href, children }: { href: string; children: ReactNode }) {
  return (
    <a className="story-next trail-next" href={href}>
      <span>{children}</span>
      <ArrowDown size={16} aria-hidden="true" />
    </a>
  );
}

/** The key under the picker: each selected source's mark, then the four stage shapes.
 * `highlight` is the source the reader is pointing at or has just added, so the
 * key says which mark on the trail is theirs. */
function TrailKey({
  sources,
  highlight,
}: {
  sources: readonly SourceName[];
  highlight: SourceName | null;
}) {
  return (
    <div className="trail-key" data-testid="ingress-key">
      {sources.length > 0 && (
        <ul aria-label="Each record carries its source">
          {sources.map((name) => (
            <li key={name} data-highlight={name === highlight || undefined}>
              <RecordMark kind="dirty" source={name} size={22} />
              <span data-key-source>{name}</span>
            </li>
          ))}
        </ul>
      )}
      <ol aria-label="Stages a record passes through">
        {STAGE_KEY.map((kind) => (
          <li key={kind}>
            <RecordMark kind={kind} ticks={sources.length} size={22} />
            <span data-key-stage>{RECORD_STATES[kind].label}</span>
          </li>
        ))}
      </ol>
    </div>
  );
}

export function StoryFlow({
  dataset,
  sources,
  volumePosition,
  locked,
  paused,
  onPause,
  onDataset,
  onSource,
  onVolume,
}: {
  dataset: number;
  sources: number[];
  volumePosition: number;
  locked: boolean;
  paused: boolean;
  onPause: (paused: boolean) => void;
  onDataset: (dataset: number) => void;
  onSource: (source: number) => void;
  onVolume: (step: number) => void;
}) {
  const [inspect, setInspect] = useState(false);
  // The source under the pointer or focus, and the one just added: either
  // lights its entry in the key. A touch has no hover, so adding is the cue there.
  const [pointing, setPointing] = useState<SourceName | null>(null);
  const [added, setAdded] = useState<SourceName | null>(null);
  const [ready, setReady] = useState(false);
  const [reduced, setReduced] = useState(false);
  const active = DEMO_DATASETS[dataset] ?? DEMO_DATASETS[0];
  const count = sources.length ? packetCount(volumePosition) : 0;
  const selected = sources.flatMap((i) => {
    const name = SOURCE_NAMES[i];
    return name ? [name] : [];
  });
  useEffect(() => {
    if (!added) return;
    const timer = window.setTimeout(() => {
      setAdded(null);
    }, 1800);
    return () => {
      window.clearTimeout(timer);
    };
  }, [added]);
  useEffect(() => {
    setReady(true);
    const preference = matchMedia("(prefers-reduced-motion: reduce)");
    const update = () => {
      setReduced(preference.matches);
    };
    update();
    preference.addEventListener("change", update);
    return () => {
      preference.removeEventListener("change", update);
    };
  }, []);
  return (
    <div data-testid="marketing-flow">
      <div className="story-flow" data-testid="pipeline-demo" data-paused={paused}>
        <section id="flow" className="story-section trail-panel" data-testid="trail-ingress-panel">
          <div className="trail-heading">
            <p className="story-eyebrow">02 / Ingress</p>
            <h2>Start with your systems.</h2>
            <p>Choose the sources. Follow their records down the trail.</p>
          </div>
          {/* Above the picker, so no wire crosses a control on its way down. */}
          <VolumeControl
            id="flow-volume"
            className="trail-volume"
            position={volumePosition}
            onChange={onVolume}
            disabled={locked}
          />
          <TrailDiagram
            name="ingress"
            paused={paused || inspect}
            count={count}
            edges={sources.map((i) => [`source-${String(i)}`, "delivery"])}
            marks={(from) => {
              const name = SOURCE_NAMES[Number(from.replace("source-", ""))];
              return { kind: "dirty", sources: name ? [name] : [] };
            }}
          >
            {/* Each button is its wire's port: the record leaves the source the reader picked. */}
            <fieldset className="trail-source-picker" disabled={locked}>
              <legend className="sr-only">Sources for {active.name}</legend>
              {SOURCE_NAMES.map((name, i) => (
                <button
                  key={name}
                  type="button"
                  aria-pressed={sources.includes(i)}
                  data-brand={sourceBrand(name)}
                  data-node={`source-${String(i)}`}
                  data-port
                  onClick={() => {
                    setAdded(sources.includes(i) ? null : name);
                    onSource(i);
                  }}
                  onPointerEnter={(event) => {
                    if (event.pointerType === "mouse") setPointing(name);
                  }}
                  onPointerLeave={() => {
                    setPointing(null);
                  }}
                  onFocus={(event) => {
                    if (event.currentTarget.matches(":focus-visible")) setPointing(name);
                  }}
                  onBlur={() => {
                    setPointing(null);
                  }}
                >
                  <SourceLogo name={name} size={18} />
                  <span>
                    {name}
                    {CUSTOM_SOURCES.has(name) && <small>Custom integration</small>}
                  </span>
                  <span className="trail-toggle" aria-hidden="true">
                    {sources.includes(i) ? "−" : "+"}
                  </span>
                </button>
              ))}
            </fieldset>
            <div data-node="delivery" className="trail-delivery">
              <span className="story-eyebrow">Source records</span>
              <strong>
                {sources.length
                  ? `${String(sources.length)} sources. One way in.`
                  : "Choose a source above to start the flow."}
              </strong>
              <p>Original values and source IDs stay attached.</p>
              <TrailKey sources={selected} highlight={pointing ?? added} />
            </div>
          </TrailDiagram>
          <TrailNext href="#dataset">Next / Give the records a dataset</TrailNext>
        </section>
        <section
          id="dataset"
          className="story-section trail-panel"
          data-testid="trail-dataset-panel"
        >
          <div className="trail-heading">
            <p className="story-eyebrow">03 / Dataset</p>
            <h2>
              Your organization.
              <br />
              <span className="story-muted">Many independent datasets.</span>
            </h2>
            <p>
              Each dataset resolves one kind of record, people or companies, with its own sources,
              matching rules, and results.
            </p>
          </div>
          <div className="trail-organization" data-trail-organization>
            <div className="trail-organization-title">
              <Database size={18} aria-hidden="true" />
              <strong>Your organization</strong>
              <span>DupeZero</span>
            </div>
            <div className="trail-dataset-choices" role="group" aria-label="Example dataset">
              {DEMO_DATASETS.map((set, i) => (
                <button
                  type="button"
                  key={set.name}
                  aria-pressed={dataset === i}
                  disabled={locked}
                  onClick={() => {
                    onDataset(i);
                  }}
                >
                  <span>
                    Dataset {String(i + 1).padStart(2, "0")} · {GRAIN_LABEL[set.grain]}
                  </span>
                  <strong>{set.name}</strong>
                  <small>{set.grainLine}</small>
                </button>
              ))}
            </div>
            <div className="trail-dataset-detail">
              <div>
                <label htmlFor="flow-dataset">Follow this dataset</label>
                <select
                  id="flow-dataset"
                  value={dataset}
                  disabled={locked}
                  onChange={(e) => {
                    onDataset(Number(e.target.value));
                  }}
                >
                  {DEMO_DATASETS.map((set, i) => (
                    <option key={set.name} value={i}>
                      {set.name}
                    </option>
                  ))}
                </select>
              </div>
              <p>
                {sources.length
                  ? sources.map((i) => SOURCE_NAMES[i]).join(" · ")
                  : "No sources selected"}
                <span>Sources assigned to {active.name}</span>
              </p>
            </div>
          </div>
          <p className="trail-note">
            A source can feed more than one dataset. Each dataset keeps its own configuration.
          </p>
          <TrailNext href="#dedupe">Next / Turn those records into entities</TrailNext>
        </section>
        <section id="dedupe" className="story-section trail-panel" data-testid="trail-dedupe-panel">
          <div className="trail-heading">
            <p className="story-eyebrow">04 / Dedupe · {active.name}</p>
            <h2>Every step has a reason.</h2>
            <p>Follow a record from the way it arrived to the entity it belongs to.</p>
          </div>
          <div className="story-flow-toolbar trail-toolbar">
            <Button
              variant="ghost"
              disabled={!ready}
              onClick={() => {
                setInspect(true);
              }}
            >
              <ScanSearch aria-hidden="true" />
              Inspect a record
            </Button>
            <Button
              variant="ghost"
              disabled={!ready || reduced}
              aria-label={paused ? "Resume pipeline" : "Pause pipeline"}
              onClick={() => {
                onPause(!paused);
              }}
            >
              {paused || reduced ? <Play aria-hidden="true" /> : <Pause aria-hidden="true" />}
              {reduced ? "Still view" : paused ? "Resume" : "Pause"}
            </Button>
          </div>
          {/* The set piece: the trail's four steps stay in normal flow as its
              beats (so the measured wires and bridges keep their ports), and
              the close-up beside them pins and scrubs with the reader's scroll.
              See scene/scroll-scene.tsx and scene/dedupe-stage.tsx. */}
          <ScrollScene
            name="dedupe"
            beats={4}
            stage={<DedupeStage example={active.scene} />}
            className="trail-scene"
          >
            <TrailDiagram
              name="dedupe"
              paused={paused || inspect}
              count={count}
              edges={[
                ["standardize", "match"],
                ["match", "review"],
                ["review", "reconcile"],
              ]}
              marks={(from) => ({
                kind: from === "standardize" ? "standardized" : "matched",
                sources: selected,
              })}
            >
              <ol className="trail-steps">
                {[
                  {
                    id: "standardize",
                    title: "Standardize",
                    reason: "Make formats consistent. Preserve the original.",
                    before: "ABC-042",
                    after: "abc-042",
                  },
                  {
                    id: "match",
                    title: "Match",
                    reason: "Compare the evidence. Find a candidate group.",
                    before: "Records A + B",
                    after: "Candidate match",
                  },
                  {
                    id: "review",
                    title: "Review",
                    reason: "Apply your policy. Inspect the close calls.",
                    before: "Evidence + policy",
                    after: "Decision recorded",
                  },
                  {
                    id: "reconcile",
                    title: "Reconcile",
                    reason: "Build the entity. Retain the source history.",
                    before: "Approved group",
                    after: `Entity ${active.example.entity}`,
                  },
                ].map((step, i) => (
                  <li key={step.id} id={`dedupe-${step.id}`} data-node={step.id}>
                    <div className="trail-step-title">
                      <span>{String(i + 1).padStart(2, "0")}</span>
                      <div>
                        <Text>{step.title}</Text>
                        <p>{step.reason}</p>
                      </div>
                    </div>
                    <div className="trail-step-example">
                      <span>{step.before}</span>
                      <ArrowDown size={12} aria-hidden="true" />
                      <strong>{step.after}</strong>
                    </div>
                    {step.id === "reconcile" && (
                      <MarkCollapse sources={selected} paused={paused || inspect} />
                    )}
                  </li>
                ))}
              </ol>
            </TrailDiagram>
          </ScrollScene>
          <TrailNext href="#egress">Next / Put the results to work</TrailNext>
        </section>
        <section id="egress" className="story-section trail-panel" data-testid="trail-egress-panel">
          <div className="trail-heading">
            <p className="story-eyebrow">05 / Egress</p>
            <h2>
              Back to the systems
              <br />
              <span className="story-muted">that need the answer.</span>
            </h2>
            <p>
              Clean records go out as exports and signed webhooks, and back into Salesforce, with
              the evidence behind them.
            </p>
          </div>
          <TrailDiagram
            name="egress"
            paused={paused || inspect}
            count={count}
            edges={[
              ["golden", "output-0"],
              ["golden", "output-1"],
              ["golden", "output-2"],
            ]}
            marks={() => ({ kind: "golden", ticks: selected.length })}
          >
            {/* The golden record opens into /features/golden-records' heading (cut.tsx). */}
            <PageMorph to="/features/golden-records">
              <div className="trail-golden" data-node="golden">
                <span className="story-eyebrow">{active.name} / Golden record</span>
                <strong>{active.example.golden}</strong>
                <p>{active.example.entity} · Source history preserved</p>
                <Link href="/features/golden-records" className="story-text-link trail-golden-link">
                  How a golden record is built <span aria-hidden="true">→</span>
                </Link>
              </div>
            </PageMorph>
            <div className="trail-destinations">
              {["Salesforce", "Exports & webhooks", "ZoomInfo"].map((name, i) => (
                <div data-node={`output-${String(i)}`} key={name}>
                  <Database size={18} aria-hidden="true" />
                  <strong>{name}</strong>
                  <small>
                    {i === 2
                      ? "Custom integration"
                      : i === 0
                        ? "Merged back, after a preview"
                        : "CSV and signed events"}
                  </small>
                </div>
              ))}
            </div>
          </TrailDiagram>
          <p className="trail-note">
            Illustrative connections. Writing back is built for Salesforce; ZoomInfo would be a
            scoped custom integration. External writes are tracked separately from resolution.
          </p>
          <a className="story-next trail-next" href="#audit" data-start-audit>
            <span>And if a match is wrong? / Follow an audit</span>
            <ArrowDown size={16} aria-hidden="true" />
          </a>
        </section>
        <Dialog open={inspect} onOpenChange={setInspect}>
          <DialogContent className="story-record-dialog">
            <DialogTitle>A record you can trace.</DialogTitle>
            <DialogDescription>
              Example evidence for {active.name}. Original values stay attached to the resolved
              entity.
            </DialogDescription>
            <dl>
              <div>
                <dt>Before</dt>
                <dd>{active.example.before}</dd>
              </div>
              <div>
                <dt>Shared identifier</dt>
                <dd>{active.example.identifier}</dd>
              </div>
              <div>
                <dt>After</dt>
                <dd>Entity {active.example.entity} · two source records</dd>
              </div>
              <div>
                <dt>Why this match?</dt>
                <dd>
                  The configured identifier agrees. Name variation remains in the evidence. Your
                  review policy decides whether to accept.
                </dd>
              </div>
            </dl>
            <a
              className="story-text-link"
              href="#audit"
              onClick={() => {
                setInspect(false);
              }}
            >
              See how a mistaken match is corrected →
            </a>
          </DialogContent>
        </Dialog>
      </div>
    </div>
  );
}
