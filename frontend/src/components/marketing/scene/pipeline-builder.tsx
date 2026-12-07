"use client";

import { useEffect, useRef, useState, type CSSProperties } from "react";
import { Minus, Play, Plus, RotateCcw } from "lucide-react";

import {
  CADENCE_LABEL,
  DATASET,
  DESTINATIONS,
  POSTER,
  RUN_CADENCES,
  SOURCES,
  calls,
  clock,
  dayAt,
  deliveries,
  printedPath,
  runTimes,
  withDestination,
  withSource,
  withoutDestination,
  withoutSource,
  type Cadence,
  type Call,
  type JsonValue,
  type Pipeline,
  type RunCadence,
} from "./pipeline-model";
import "./pipeline-builder.css";

/** How long the example day takes to play, in milliseconds. */
const DAY_MS = 14_000;
/**
 * How much of the day panel must be on screen before the day plays by itself.
 * The panel, not the whole builder: stacked on a phone the builder is several
 * screens tall, and 40% of it can never be on screen at once.
 */
const SEEN = 0.4;

/** A run's time of day; the day's last run is at midnight. */
function runLabel(at: number): string {
  return at >= 24 ? "midnight" : clock(at);
}

function reducedMotion(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

/** A compact JSON line, as the guide's curl examples send it. */
function compact(value: JsonValue): string {
  return JSON.stringify(value);
}

function CallRow({ call }: { call: Call }) {
  return (
    <li className="pipe-call" data-piece={call.piece} data-testid={`pipeline-call-${call.id}`}>
      <span className="pipe-call-what">{call.what}</span>
      <code className="pipe-call-line">
        <strong>{call.method}</strong> {printedPath(call)}
      </code>
      {call.body && <code className="pipe-call-body">{compact(call.body)}</code>}
      {call.line && <code className="pipe-call-body">{call.line}</code>}
    </li>
  );
}

/**
 * The pipeline builder on /product (#1626): one dataset, Accounts, built in
 * front of the visitor. Sources go in on the left, each on its own cadence;
 * the run resolves what arrived; destinations take the golden records out on
 * the right. Beneath it, one example day plays: each source's deliveries land
 * on its own schedule, the run sweeps them up, and the destinations answer.
 * Beside that, the calls a customer would send for exactly this pipeline.
 *
 * Every slot is rendered in both of its states from the server render on —
 * the piece and the button that adds it share one grid cell, and the one not
 * in use is `inert` — so adding is a cross-fade inside a cell that never
 * changes size, removing retracts the piece the same way, and hydration swaps
 * nothing in the page's flow.
 *
 * The first render is the poster: three sources, three destinations, the day
 * already played out. Without JavaScript or with reduced motion, that is the
 * whole scene. Otherwise the day plays once when its panel is first seen,
 * and again on Play.
 */
export function PipelineBuilder() {
  const [pipeline, setPipeline] = useState<Pipeline>(POSTER);
  /** The day's clock in hours; 24 is the end of the day, the poster's. */
  const [hour, setHour] = useState(24);
  const [playing, setPlaying] = useState(false);
  /** False until hydration: the controls that only change the pipeline hide until then. */
  const [ready, setReady] = useState(false);
  /** How many times the day has been asked to play; each change starts one take. */
  const [take, setTake] = useState(0);
  const dayPanel = useRef<HTMLElement>(null);
  /** Where focus goes after a piece is added or removed, by element id. */
  const focusNext = useRef<string | null>(null);

  /** Rewind the day and play it. Reduced motion keeps the finished day. */
  const play = () => {
    if (reducedMotion()) return;
    setHour(0);
    setPlaying(true);
    setTake((count) => count + 1);
  };

  // One take of the day: the clock advances on animation frames, in
  // quarter-hour steps, since every delivery in the model lands on one.
  useEffect(() => {
    if (take === 0) return;
    let frame = 0;
    const start = performance.now();
    const step = (now: number) => {
      const t = Math.min(24, ((now - start) / DAY_MS) * 24);
      setHour(Math.floor(t * 4) / 4);
      if (t < 24) frame = requestAnimationFrame(step);
      else setPlaying(false);
    };
    frame = requestAnimationFrame(step);
    return () => {
      cancelAnimationFrame(frame);
    };
  }, [take]);

  // Hydrated: the controls appear. Then the day plays once, when first seen.
  useEffect(() => {
    setReady(true);
    const element = dayPanel.current;
    if (!element || typeof IntersectionObserver === "undefined" || reducedMotion()) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some((entry) => entry.intersectionRatio >= SEEN)) return;
        observer.disconnect();
        setHour(0);
        setPlaying(true);
        setTake((count) => count + 1);
      },
      { threshold: SEEN },
    );
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, []);

  useEffect(() => {
    if (focusNext.current === null) return;
    document.getElementById(focusNext.current)?.focus();
    focusNext.current = null;
  }, [pipeline]);

  const day = dayAt(pipeline, hour);
  const fired = runTimes(pipeline.run).filter((at) => at <= hour);
  const lastRun = day.lastRun;
  const list = calls(pipeline);
  const sourceCount = Object.keys(pipeline.sources).length;

  /** Apply one edit to the latest pipeline (never a render's stale copy), then move focus. */
  const change = (edit: (current: Pipeline) => Pipeline, focus: string) => {
    focusNext.current = focus;
    setPipeline(edit);
  };

  return (
    <div
      className="pipe"
      data-testid="pipeline-builder"
      data-playing={playing}
      data-ready={ready ? "" : undefined}
      style={{ "--pipe-hour": hour / 24 } as CSSProperties}
    >
      <div className="pipe-board">
        <section className="pipe-col pipe-in" aria-labelledby="pipe-in-title">
          <h3 id="pipe-in-title" className="pipe-col-title">
            Sources{" "}
            <span>
              {sourceCount} of {SOURCES.length}
            </span>
          </h3>
          <ul className="pipe-slots">
            {SOURCES.map((spec) => {
              const cadence = pipeline.sources[spec.key];
              const on = cadence !== undefined;
              const landed = on ? deliveries(spec.key, cadence).filter((d) => d.at <= hour) : [];
              return (
                <li
                  key={spec.key}
                  className="pipe-slot"
                  data-on={on}
                  data-testid={`pipeline-source-${spec.key}`}
                >
                  <div className="pipe-piece" inert={!on} aria-hidden={!on}>
                    <p className="pipe-piece-name">
                      <strong>{spec.label}</strong>
                      <span>{spec.how}</span>
                    </p>
                    {spec.cadences.length > 1 ? (
                      <fieldset className="pipe-cadence">
                        <legend className="sr-only">How often {spec.label} is pulled</legend>
                        {spec.cadences.map((option) => (
                          <label key={option} className="pipe-chip" data-choice>
                            <input
                              type="radio"
                              name={`pipe-cadence-${spec.key}`}
                              value={option}
                              checked={cadence === option}
                              onChange={() => {
                                setPipeline((current) => withSource(current, spec.key, option));
                              }}
                            />
                            {CADENCE_LABEL[option]}
                          </label>
                        ))}
                      </fieldset>
                    ) : (
                      <p className="pipe-cadence">
                        <span className="pipe-chip">
                          {CADENCE_LABEL[spec.cadences[0] as Cadence]}
                        </span>
                      </p>
                    )}
                    <button
                      type="button"
                      id={`pipe-remove-${spec.key}`}
                      className="pipe-remove"
                      aria-label={`Remove ${spec.label} as a source`}
                      onClick={() => {
                        change(
                          (current) => withoutSource(current, spec.key),
                          `pipe-add-${spec.key}`,
                        );
                      }}
                    >
                      <Minus aria-hidden="true" />
                    </button>
                    {/* One mark per delivery so far; it travels the wire to the dataset. */}
                    <span className="pipe-wire" aria-hidden="true">
                      {playing && landed.length > 0 && (
                        <span key={landed.length} className="pipe-record" />
                      )}
                    </span>
                  </div>
                  <button
                    type="button"
                    id={`pipe-add-${spec.key}`}
                    className="pipe-add"
                    aria-label={`Add ${spec.label} as a source`}
                    disabled={!ready}
                    inert={on}
                    aria-hidden={on}
                    onClick={() => {
                      change((current) => withSource(current, spec.key), `pipe-remove-${spec.key}`);
                    }}
                  >
                    <Plus aria-hidden="true" />
                    Add {spec.label}
                  </button>
                </li>
              );
            })}
          </ul>
        </section>

        <div className="pipe-core" data-testid="pipeline-dataset">
          <p className="pipe-core-eyebrow">Dataset</p>
          <p className="pipe-core-name">{DATASET.label}</p>
          <p className="pipe-core-grain">{DATASET.grain}</p>
          <label className="pipe-core-run">
            <span>Run</span>
            <select
              value={pipeline.run}
              onChange={(event) => {
                setPipeline((current) => ({ ...current, run: event.target.value as RunCadence }));
              }}
              data-testid="pipeline-run"
            >
              {RUN_CADENCES.map((option) => (
                <option key={option.key} value={option.key}>
                  {option.label}
                </option>
              ))}
            </select>
          </label>
          <dl className="pipe-core-counts" aria-live="off">
            <div>
              <dt>Waiting</dt>
              <dd data-testid="pipeline-waiting">{day.waiting.toLocaleString("en-US")}</dd>
            </div>
            <div>
              <dt>Resolved</dt>
              <dd data-testid="pipeline-resolved">{day.resolved.toLocaleString("en-US")}</dd>
            </div>
          </dl>
          <p className="pipe-core-last">
            {lastRun === null ? "No run yet today" : `Last run ${runLabel(lastRun)}`}
          </p>
        </div>

        <section className="pipe-col pipe-out" aria-labelledby="pipe-out-title">
          <h3 id="pipe-out-title" className="pipe-col-title">
            Destinations{" "}
            <span>
              {pipeline.destinations.length} of {DESTINATIONS.length}
            </span>
          </h3>
          <ul className="pipe-slots">
            {DESTINATIONS.map((spec) => {
              const on = pipeline.destinations.includes(spec.key);
              const answered = on && spec.afterRun !== null && lastRun !== null;
              return (
                <li
                  key={spec.key}
                  className="pipe-slot"
                  data-on={on}
                  data-testid={`pipeline-destination-${spec.key}`}
                >
                  <div className="pipe-piece" inert={!on} aria-hidden={!on}>
                    <span className="pipe-wire" aria-hidden="true">
                      {playing && answered && <span key={fired.length} className="pipe-record" />}
                    </span>
                    <p className="pipe-piece-name">
                      <strong>{spec.label}</strong>
                      <span>{spec.how}</span>
                    </p>
                    <p className="pipe-cadence">
                      <span className="pipe-chip">{spec.when}</span>
                      <span className="pipe-status" data-testid={`pipeline-status-${spec.key}`}>
                        {spec.afterRun === null
                          ? "when you ask"
                          : lastRun === null
                            ? "waiting for the first run"
                            : `${spec.afterRun}, ${runLabel(lastRun)}`}
                      </span>
                    </p>
                    <button
                      type="button"
                      id={`pipe-remove-${spec.key}`}
                      className="pipe-remove"
                      aria-label={`Remove ${spec.label} as a destination`}
                      onClick={() => {
                        change(
                          (current) => withoutDestination(current, spec.key),
                          `pipe-add-${spec.key}`,
                        );
                      }}
                    >
                      <Minus aria-hidden="true" />
                    </button>
                  </div>
                  <button
                    type="button"
                    id={`pipe-add-${spec.key}`}
                    className="pipe-add"
                    aria-label={`Add ${spec.label} as a destination`}
                    disabled={!ready}
                    inert={on}
                    aria-hidden={on}
                    onClick={() => {
                      change(
                        (current) => withDestination(current, spec.key),
                        `pipe-remove-${spec.key}`,
                      );
                    }}
                  >
                    <Plus aria-hidden="true" />
                    Add {spec.label}
                  </button>
                </li>
              );
            })}
          </ul>
        </section>
      </div>

      <div className="pipe-lower">
        <section ref={dayPanel} className="pipe-day" aria-labelledby="pipe-day-title">
          <header className="pipe-day-head">
            <h3 id="pipe-day-title" className="pipe-col-title">
              One example day
            </h3>
            <span className="pipe-day-clock" data-testid="pipeline-clock">
              {clock(hour)}
            </span>
            <button
              type="button"
              className="pipe-play"
              onClick={play}
              disabled={!ready || playing}
              data-testid="pipeline-play"
            >
              {hour >= 24 ? <RotateCcw aria-hidden="true" /> : <Play aria-hidden="true" />}
              Play the day
            </button>
          </header>
          <ol className="pipe-lanes">
            {SOURCES.map((spec) => {
              const cadence = pipeline.sources[spec.key];
              return (
                <li key={spec.key} className="pipe-lane" data-on={cadence !== undefined}>
                  <span className="pipe-lane-name">
                    {spec.label}{" "}
                    <small>
                      {cadence === undefined ? "not added" : CADENCE_LABEL[cadence].toLowerCase()}
                    </small>
                  </span>
                  <span className="pipe-lane-track" aria-hidden="true">
                    {(cadence === undefined ? [] : deliveries(spec.key, cadence)).map(
                      (delivery) => (
                        <span
                          key={delivery.at}
                          className="pipe-tick"
                          data-landed={delivery.at <= hour}
                          style={{ "--at": delivery.at / 24 } as CSSProperties}
                        />
                      ),
                    )}
                  </span>
                </li>
              );
            })}
            <li className="pipe-lane" data-run>
              <span className="pipe-lane-name">
                Run{" "}
                <small>
                  {(RUN_CADENCES.find((r) => r.key === pipeline.run)?.label ?? "").toLowerCase()}
                </small>
              </span>
              <span className="pipe-lane-track" aria-hidden="true">
                {runTimes(pipeline.run).map((at) => (
                  <span
                    key={at}
                    className="pipe-tick"
                    data-run
                    data-landed={at <= hour}
                    style={{ "--at": at / 24 } as CSSProperties}
                  />
                ))}
              </span>
            </li>
            <li className="pipe-playhead" aria-hidden="true" />
          </ol>
          <p className="pipe-day-note">
            {sourceCount === 0
              ? "No sources yet — add one, and its records start arriving."
              : `${String(day.runs)} ${day.runs === 1 ? "run" : "runs"} so far today, ${day.resolved.toLocaleString("en-US")} records resolved into golden records.`}
          </p>
        </section>

        <section className="pipe-calls" aria-labelledby="pipe-calls-title">
          <h3 id="pipe-calls-title" className="pipe-col-title">
            The calls behind it
          </h3>
          {/* Scrolls inside a fixed height, so adding a piece never moves the page;
              focusable, so a keyboard can scroll it too. */}
          <ol
            className="pipe-call-list"
            data-testid="pipeline-calls"
            tabIndex={0}
            aria-labelledby="pipe-calls-title"
          >
            {list.map((call) => (
              <CallRow key={call.id} call={call} />
            ))}
          </ol>
        </section>
      </div>
    </div>
  );
}
