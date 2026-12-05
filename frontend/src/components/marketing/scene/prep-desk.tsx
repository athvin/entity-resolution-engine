"use client";

import {
  ArrowDown,
  ArrowUp,
  Check,
  CircleAlert,
  CircleX,
  Info,
  Plus,
  Wand2,
  X,
} from "lucide-react";
import { Fragment, useCallback, useEffect, useReducer, useRef, useState } from "react";
import { flushSync } from "react-dom";

import { Button } from "@/components/ui/button";
import { attributeLabel } from "@/lib/domain/attributes";
import { BUILDER_OPS } from "@/lib/domain/transform-rules";
import type { ProfileFindingRow } from "@/lib/query/profile";

import {
  AI_ANSWER,
  AI_SILENT_ON,
  DATASET,
  DESK_START,
  FIELDS,
  FORM_ERRORS,
  FORM_START,
  MAX_RULES,
  PREVIEW_CALL,
  ROWS,
  SEVERITY_HEADING,
  SOURCE,
  buildRule,
  describeRule,
  fieldOf,
  fillRate,
  findingsOf,
  formValues,
  holds,
  longestStatuses,
  playScript,
  previewOf,
  previewSummary,
  profileOf,
  reduceDesk,
  requestBody,
  roomFor,
  sentFor,
  standardizedMoved,
  suggestionsOf,
  transformsYaml,
  type DeskAction,
  type DeskState,
  type Field,
  type FieldKey,
} from "./prep-model";
import "./prep-desk.css";

type Dispatch = (action: DeskAction) => void;

const STATUS_GHOSTS = longestStatuses();
const SUMMARY_GHOSTS = FIELDS.map((field) => previewSummary(previewOf(field.key, [])));
const FULL_NOTE = `This desk holds ${String(MAX_RULES)} rules per field: remove one to add another.`;
const NOTE_GHOSTS = [FULL_NOTE, ...FORM_ERRORS];
const GLYPH = { error: CircleX, warning: CircleAlert, info: Info } as const;
const SEVERITIES: ProfileFindingRow["severity"][] = ["error", "warning", "info"];

/** Between the steps of "Play it for me". */
const BEAT = 1300;
/** How long AI takes to answer on the desk: long enough to see it asked. */
const THINKING = 700;

function reducedMotion(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

/** The profile's sentences carry column names in backticks; set them as code. */
function Message({ text }: { text: string }) {
  return (
    <>
      {text
        .split("`")
        .map((part, index) =>
          index % 2 === 1 ? (
            <code key={index}>{part}</code>
          ) : (
            <Fragment key={index}>{part}</Fragment>
          ),
        )}
    </>
  );
}

/** `12%`, as the transform builder's profile strip prints a share. */
function share(value: number): string {
  return `${String(Math.round(value * 100))}%`;
}

/** Every field's version of a part sits in one cell; only the chosen one shows. */
function hidden(shown: boolean) {
  return shown ? {} : { "aria-hidden": true as const, inert: true };
}

/** Step 1: the column as delivered, from the source's raw profile. */
function ColumnProfile({ field, shown }: { field: Field; shown: boolean }) {
  const shape = profileOf(field.key);
  const findings = findingsOf(field.key);
  return (
    <div className="prep-cell" data-shown={shown} {...hidden(shown)}>
      <p className="prep-mapped">
        <strong>{field.label}</strong>
        <span>
          mapped from <code>{field.column}</code>
        </span>
      </p>
      <dl className="prep-stats">
        <div>
          <dt>Filled</dt>
          <dd>{share(fillRate(shape))}</dd>
        </div>
        <div>
          <dt>Distinct</dt>
          <dd>{shape.distinct_exact ?? "—"}</dd>
        </div>
        <div>
          <dt>After case and spacing</dt>
          <dd>{shape.distinct_normalized ?? "—"}</dd>
        </div>
      </dl>
      <ul className="prep-tops" aria-label={`${field.column}'s most frequent values`}>
        {shape.top_values.slice(0, 6).map((top) => (
          <li key={top.rank}>
            <span>{top.value ?? "—"}</span> · {share(top.share)}
          </li>
        ))}
      </ul>
      <div className="prep-findings">
        {findings.length === 0 ? (
          <p className="prep-clean">
            Nothing to report: every check this profile ran came back clean.
          </p>
        ) : (
          SEVERITIES.map((severity) => {
            const rows = findings.filter((finding) => finding.severity === severity);
            if (rows.length === 0) return null;
            const Glyph = GLYPH[severity];
            return (
              <div key={severity} className="prep-severity" data-severity={severity}>
                <p className="prep-severity-head">{SEVERITY_HEADING[severity]}</p>
                {rows.map((finding) => (
                  <p key={finding.code} className="prep-finding" data-code={finding.code}>
                    <Glyph aria-hidden="true" />
                    <span>
                      <span className="prep-code">{finding.code}</span>{" "}
                      <Message text={finding.message} />
                    </span>
                  </p>
                ))}
              </div>
            );
          })
        )}
      </div>
    </div>
  );
}

/** The rules a field's profile offers, each a press away. */
function Suggestions({
  field,
  state,
  shown,
  dispatch,
}: {
  field: Field;
  state: DeskState;
  shown: boolean;
  dispatch: Dispatch;
}) {
  const suggestions = suggestionsOf(field.key);
  const findings = new Set(findingsOf(field.key).map((finding) => finding.code));
  const rules = state.rules[field.key];
  return (
    <div className="prep-cell" data-shown={shown} {...hidden(shown)}>
      <p className="prep-label">Suggested from the profile</p>
      <ul className="prep-suggestions">
        {suggestions.map((suggestion) => {
          const added = holds(rules, suggestion.rules);
          const full = !roomFor(state, suggestion.rules.length, field.key);
          return (
            <li key={suggestion.id} data-suggestion={suggestion.id}>
              <Button
                variant="outline"
                disabled={added || full}
                onClick={() => {
                  dispatch({ type: "suggest", id: suggestion.id });
                }}
              >
                {added ? <Check aria-hidden="true" /> : <Wand2 aria-hidden="true" />}
                {suggestion.label}
              </Button>
              <span className="prep-reason">
                {/* A finding's rule answers the sentence printed just above it;
                    say which, rather than print the sentence twice. */}
                {findings.has(suggestion.id) ? (
                  `For ${suggestion.id}, above.`
                ) : (
                  <Message text={suggestion.reason} />
                )}
              </span>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

/** The add form: the builder's operations, filled with a rule worth trying. */
function AddRule({ field, full, onAdd }: { field: FieldKey; full: boolean; onAdd: Dispatch }) {
  const [op, setOp] = useState(FORM_START[field].op);
  const [values, setValues] = useState<Record<string, string>>(() =>
    formValues(field, FORM_START[field].op),
  );
  const [error, setError] = useState<string | null>(null);
  const spec = BUILDER_OPS.find((candidate) => candidate.op === op);
  const params = spec?.params ?? [];
  return (
    <form
      className="prep-add"
      onSubmit={(event) => {
        event.preventDefault();
        const built = buildRule(op, values);
        if ("error" in built) {
          setError(built.error);
          return;
        }
        setError(null);
        onAdd({ type: "add", rule: built.rule });
      }}
    >
      <label className="prep-add-op">
        <span>Add a rule</span>
        <select
          value={op}
          onChange={(event) => {
            setOp(event.target.value);
            setValues(formValues(field, event.target.value));
            setError(null);
          }}
        >
          {BUILDER_OPS.map((candidate) => (
            <option key={candidate.op} value={candidate.op}>
              {candidate.label}
            </option>
          ))}
        </select>
      </label>
      {/* Two parameter slots always, so the form keeps its size whichever
          operation is chosen; an unused slot is held, not drawn. */}
      {[0, 1].map((slot) => {
        const param = params[slot];
        if (!param)
          return (
            <span key={`empty-${String(slot)}`} className="prep-add-slot" aria-hidden="true" />
          );
        return (
          <label key={`${op}:${param.key}`} className="prep-add-param">
            <span>{param.label}</span>
            <input
              value={values[param.key] ?? ""}
              inputMode={param.kind === "number" ? "numeric" : undefined}
              spellCheck={false}
              autoComplete="off"
              onChange={(event) => {
                const next = event.target.value;
                setValues((current) => ({ ...current, [param.key]: next }));
              }}
            />
          </label>
        );
      })}
      <Button type="submit" className="prep-add-button" disabled={full}>
        <Plus aria-hidden="true" />
        Add
      </Button>
      {/* The longest things it can say are held under what it says now, so
          an error never grows the form. */}
      <p className="prep-add-note">
        {NOTE_GHOSTS.map((ghost) => (
          <span key={ghost} className="prep-ghost" aria-hidden="true">
            {ghost}
          </span>
        ))}
        <span role={error === null ? undefined : "alert"}>{error ?? (full ? FULL_NOTE : "")}</span>
      </p>
    </form>
  );
}

/** Step 2: the field's rules, in order, with room for four. */
function RuleList({ state, dispatch }: { state: DeskState; dispatch: Dispatch }) {
  const field = fieldOf(state.field);
  const rules = state.rules[state.field];
  const list = useRef<HTMLOListElement>(null);
  const focusSlot = (index: number, act: "up" | "down" | "remove") => {
    const slot = list.current?.querySelector<HTMLButtonElement>(
      `[data-slot="${String(index)}"] [data-act="${act}"]:not(:disabled)`,
    );
    const fallback = list.current?.querySelector<HTMLButtonElement>(
      `[data-slot="${String(index)}"] [data-act]:not(:disabled)`,
    );
    (slot ?? fallback)?.focus();
  };
  return (
    <ol ref={list} className="prep-rules" aria-label={`Cleanup rules for ${field.label}`}>
      {rules.map((rule, index) => (
        <li
          key={`${String(index)}:${JSON.stringify(rule)}`}
          className="prep-rule"
          data-slot={index}
        >
          <span className="prep-rule-n" aria-hidden="true">
            {index + 1}
          </span>
          <code className="prep-rule-text">{describeRule(rule)}</code>
          <span className="prep-rule-acts">
            <button
              type="button"
              data-act="up"
              aria-label={`Move rule ${String(index + 1)}, ${describeRule(rule)}, earlier`}
              disabled={index === 0}
              onClick={() => {
                flushSync(() => {
                  dispatch({ type: "move", index, delta: -1 });
                });
                focusSlot(index - 1, "up");
              }}
            >
              <ArrowUp aria-hidden="true" />
            </button>
            <button
              type="button"
              data-act="down"
              aria-label={`Move rule ${String(index + 1)}, ${describeRule(rule)}, later`}
              disabled={index === rules.length - 1}
              onClick={() => {
                flushSync(() => {
                  dispatch({ type: "move", index, delta: 1 });
                });
                focusSlot(index + 1, "down");
              }}
            >
              <ArrowDown aria-hidden="true" />
            </button>
            <button
              type="button"
              data-act="remove"
              aria-label={`Remove rule ${String(index + 1)}, ${describeRule(rule)}`}
              onClick={() => {
                flushSync(() => {
                  dispatch({ type: "remove", index });
                });
                if (rules.length > 1) focusSlot(Math.min(index, rules.length - 2), "remove");
                else
                  list.current
                    ?.closest(".prep-panel")
                    ?.querySelector<HTMLSelectElement>("select")
                    ?.focus();
              }}
            >
              <X aria-hidden="true" />
            </button>
          </span>
        </li>
      ))}
      {Array.from({ length: MAX_RULES - rules.length }, (_, offset) =>
        rules.length === 0 && offset === 0 ? (
          <li key="none" className="prep-rule" data-empty="true">
            <span className="prep-rule-none">
              No rules yet: each value is standardized as delivered.
            </span>
          </li>
        ) : (
          <li
            key={`empty-${String(offset)}`}
            className="prep-rule"
            data-empty="true"
            aria-hidden="true"
          />
        ),
      )}
    </ol>
  );
}

/** Step 3: every sample value, through each rule and the stage. */
function PreviewTable({ state }: { state: DeskState }) {
  const field = fieldOf(state.field);
  const rules = state.rules[state.field];
  const preview = previewOf(state.field, rules);
  const standardized = field.standardized;
  return (
    <>
      {/* Each field's sentence is held under the one on show, so the table
          never moves when the field changes. */}
      <p className="prep-summary">
        {SUMMARY_GHOSTS.map((ghost) => (
          <span key={ghost} className="prep-ghost" aria-hidden="true">
            {ghost}
          </span>
        ))}
        <span id="prep-summary" data-testid="prep-summary">
          {previewSummary(preview)}
        </span>
      </p>
      {/* Scrolls sideways when the rules outgrow it, so it takes focus and a
          name (axe: scrollable-region-focusable). */}
      <div
        className="prep-table-scroll"
        role="region"
        aria-label={`${field.label}: before and after the rules`}
        tabIndex={0}
      >
        <table className="prep-table" aria-describedby="prep-summary" data-testid="prep-table">
          <thead>
            <tr>
              <th scope="col" className="prep-raw">
                <span className="prep-cell-text">As delivered</span>
              </th>
              {rules.map((rule, index) => (
                <th key={`${String(index)}:${JSON.stringify(rule)}`} scope="col">
                  <span className="prep-cell-text">{describeRule(rule)}</span>
                </th>
              ))}
              <th scope="col" className="prep-pin">
                <span className="prep-cell-text">
                  {attributeLabel(standardized)} (standardized)
                </span>
              </th>
              <th scope="col" className="prep-num">
                Records
              </th>
            </tr>
          </thead>
          <tbody>
            {preview.values.map((value, row) => {
              const changed = value.final_value !== value.raw;
              const now = value.standardized[0]?.value ?? null;
              const moved = standardizedMoved(state.field, value.raw, now);
              return (
                <tr key={`${state.field}:${String(row)}`} data-changed={changed} data-row={row}>
                  <td className="prep-raw">
                    <span className="prep-cell-text">
                      {value.raw === "" ? (
                        <span className="prep-blank">blank</span>
                      ) : (
                        (value.raw ?? "—")
                      )}
                    </span>
                  </td>
                  {value.steps.map((step, index) => (
                    <td
                      key={`${String(index)}:${step ?? "null"}`}
                      data-final={index === value.steps.length - 1 && changed}
                    >
                      <span className="prep-cell-text prep-value">
                        {step === "" ? <span className="prep-blank">blank</span> : (step ?? "—")}
                      </span>
                    </td>
                  ))}
                  <td className="prep-pin" data-moved={moved} data-testid="prep-standardized">
                    <span className="prep-cell-text prep-value" key={now ?? "null"}>
                      {now ?? "—"}
                    </span>
                  </td>
                  <td className="prep-num">{value.records}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </>
  );
}

/** What source analysis sends the model for a column, one key a line. */
function SentLines({ field }: { field: FieldKey }) {
  const sent = sentFor(field);
  const lines = [
    `"name": ${JSON.stringify(sent.name)},`,
    `"fill_rate": ${String(sent.fill_rate)},`,
    `"distinct_ratio": ${String(sent.distinct_ratio)},`,
    `"shapes": [${sent.shapes.map((shape) => JSON.stringify(shape)).join(", ")}],`,
    `"letter_case": ${JSON.stringify(sent.letter_case)},`,
    `"padded_share": ${String(sent.padded_share)},`,
    `"parses_as_number": ${String(sent.parses_as_number)},`,
  ];
  return (
    <code>
      <span className="prep-code-line">{"{"}</span>
      {lines.map((line) => (
        <span key={line} className="prep-code-line" data-indent="true">
          {line}
        </span>
      ))}
      <span className="prep-code-line" data-indent="true" data-elided="true">
        … lengths and the other parse rates
      </span>
      <span className="prep-code-line">{"}"}</span>
    </code>
  );
}

/** Source analysis: what the model is sent, and what it proposes. */
function AskAi({
  state,
  thinking,
  onAsk,
  dispatch,
}: {
  state: DeskState;
  thinking: boolean;
  onAsk: () => void;
  dispatch: Dispatch;
}) {
  const silent = AI_SILENT_ON.map((field) => field.label).join(" or ");
  return (
    <section className="prep-panel prep-ai" aria-labelledby="prep-ai-title" data-testid="prep-ai">
      <h3 id="prep-ai-title" className="prep-title">
        Suggest cleanup with AI
        <span>Analysing a source proposes rules. Nothing is applied until you add one.</span>
      </h3>
      <p className="prep-label">What the model is sent</p>
      <div className="prep-stack">
        {FIELDS.map((field) => (
          <div
            key={field.key}
            className="prep-cell prep-code-scroll"
            data-shown={field.key === state.field}
            {...(field.key === state.field
              ? {
                  role: "region",
                  "aria-label": `What the model is sent for ${field.column}`,
                  tabIndex: 0,
                }
              : hidden(false))}
          >
            <pre>
              <SentLines field={field.key} />
            </pre>
          </div>
        ))}
      </div>
      <p className="prep-note">
        Statistics and the shapes of the most frequent values: letters as a, digits as 9. Never a
        value.
      </p>
      <Button
        variant="outline"
        className="prep-ask"
        disabled={state.asked || thinking}
        onClick={onAsk}
        data-testid="prep-ask"
      >
        {thinking ? "Analysing…" : state.asked ? "Answered" : "Suggest cleanup"}
      </Button>
      <div className="prep-stack">
        <p
          className="prep-cell prep-answer-none"
          data-shown={!state.asked}
          {...hidden(!state.asked)}
        >
          Not asked yet.
        </p>
        <div className="prep-cell prep-answer" data-shown={state.asked} {...hidden(state.asked)}>
          <ul>
            {AI_ANSWER.map((proposal, index) => {
              const field = fieldOf(proposal.attribute);
              const added = holds(state.rules[proposal.attribute], [proposal.rule]);
              const full = !roomFor(state, 1, proposal.attribute);
              return (
                <li key={`${proposal.attribute}:${JSON.stringify(proposal.rule)}`}>
                  <p>
                    <strong>{field.label}</strong>: <code>{describeRule(proposal.rule)}</code>
                  </p>
                  <p className="prep-reason">{proposal.reason}</p>
                  <Button
                    variant="outline"
                    disabled={added || full}
                    onClick={() => {
                      dispatch({ type: "adopt", index });
                    }}
                  >
                    {added ? <Check aria-hidden="true" /> : <Plus aria-hidden="true" />}
                    {added ? `Added to ${field.label}` : `Add to ${field.label}`}
                  </Button>
                </li>
              );
            })}
          </ul>
          {silent !== "" && (
            <p className="prep-note">
              Nothing proposed for {silent}: it leaves out what it is not sure of.
            </p>
          )}
        </div>
      </div>
    </section>
  );
}

/** The same preview as an API call, with the draft the studio would send. */
function ApiCall({ state }: { state: DeskState }) {
  const path = PREVIEW_CALL.operation.replace("{ds}", DATASET.slug);
  return (
    <figure className="prep-panel prep-api" data-testid="prep-api">
      <figcaption className="prep-title">
        As an API call
        <span>The same preview, from a script. The draft is the dataset&apos;s config.</span>
      </figcaption>
      <div
        className="prep-code-scroll prep-api-scroll"
        role="region"
        aria-label="The API call this preview makes"
        tabIndex={0}
      >
        <pre>
          <code>
            <span className="prep-code-line" data-kind="request">
              {PREVIEW_CALL.method} {path}
            </span>
            {requestBody(state).map((line) => (
              <span key={line} className="prep-code-line">
                {line}
              </span>
            ))}
            <span className="prep-code-line" data-gap="true" data-elided="true">
              # the draft, as YAML
            </span>
            <span className="prep-code-line">entity_type: account</span>
            <span className="prep-code-line" data-elided="true">
              …
            </span>
            {transformsYaml(state).map((line, index) => (
              <span
                key={`${String(index)}:${line.text}`}
                className="prep-code-line"
                data-changed={line.changed}
                data-elided={line.text.trimStart().startsWith("#")}
              >
                {line.text}
              </span>
            ))}
          </code>
        </pre>
      </div>
    </figure>
  );
}

/**
 * /features/data-prep's desk: a partner's account list, delivered as a CSV
 * upload. The visitor picks a field and sees its column as the delivery
 * profile reports it, with the findings; adds the rules the profile offers,
 * rules of their own from the builder's operations, or the one AI proposes;
 * and watches every sample value change, step by step and down to what the
 * stage standardizes. Beside it, what AI is sent, and the preview as an API
 * call.
 *
 * Every value is computed by prep-model.ts; nothing is written per state.
 * Every control is native, so the desk works from the keyboard, and every
 * part reserves its largest state, so the page under it never moves.
 */
export function PrepDesk() {
  const [state, dispatch] = useReducer(reduceDesk, DESK_START);
  const [playing, setPlaying] = useState(false);
  const [thinking, setThinking] = useState(false);
  const timers = useRef<number[]>([]);

  const clear = useCallback(() => {
    for (const timer of timers.current) window.clearTimeout(timer);
    timers.current = [];
  }, []);
  useEffect(() => clear, [clear]);

  /** Anything the visitor does takes the controls back from "Play it for me". */
  const visitor: Dispatch = (action) => {
    clear();
    setPlaying(false);
    setThinking(false);
    dispatch(action);
  };

  const ask = () => {
    clear();
    setPlaying(false);
    if (reducedMotion()) {
      dispatch({ type: "ask" });
      return;
    }
    setThinking(true);
    timers.current.push(
      window.setTimeout(() => {
        setThinking(false);
        dispatch({ type: "ask" });
      }, THINKING),
    );
  };

  const play = () => {
    clear();
    setThinking(false);
    const script = playScript();
    if (reducedMotion()) {
      for (const action of script) dispatch(action);
      return;
    }
    setPlaying(true);
    script.forEach((action, index) => {
      timers.current.push(
        window.setTimeout(() => {
          dispatch(action);
          if (index === script.length - 1) setPlaying(false);
        }, BEAT * index),
      );
    });
  };

  const stop = () => {
    clear();
    setPlaying(false);
  };

  const field = fieldOf(state.field);
  const full = !roomFor(state, 1);
  return (
    <div className="prep-desk" data-testid="prep-desk" data-field={state.field}>
      <div className="prep-main">
        <section className="prep-panel" aria-labelledby="prep-source-title">
          <h3 id="prep-source-title" className="prep-title">
            <span className="prep-step" aria-hidden="true">
              1
            </span>
            The column as delivered
            <span>
              {SOURCE.file}, a {SOURCE.via} to {DATASET.name}: {String(ROWS.length)} records,
              profiled as they landed.
            </span>
          </h3>
          <fieldset className="prep-fields">
            <legend>Field</legend>
            <div className="prep-options">
              {FIELDS.map((option) => {
                const id = `prep-field-${option.key}`;
                return (
                  <span key={option.key} className="prep-option">
                    <input
                      type="radio"
                      id={id}
                      name="prep-field"
                      value={option.key}
                      checked={state.field === option.key}
                      onChange={() => {
                        visitor({ type: "field", field: option.key });
                      }}
                    />
                    <label htmlFor={id}>{option.label}</label>
                  </span>
                );
              })}
            </div>
          </fieldset>
          <div className="prep-stack" data-testid="prep-profile">
            {FIELDS.map((option) => (
              <ColumnProfile key={option.key} field={option} shown={option.key === state.field} />
            ))}
          </div>
        </section>

        <section className="prep-panel" aria-labelledby="prep-rules-title">
          <h3 id="prep-rules-title" className="prep-title">
            <span className="prep-step" aria-hidden="true">
              2
            </span>
            Cleanup rules for {field.label}
            <span>
              Applied in order to the raw value, before standardization. The original is kept.
            </span>
          </h3>
          <div className="prep-stack" data-testid="prep-suggestions">
            {FIELDS.map((option) => (
              <Suggestions
                key={option.key}
                field={option}
                state={state}
                shown={option.key === state.field}
                dispatch={visitor}
              />
            ))}
          </div>
          <RuleList state={state} dispatch={visitor} />
          <AddRule key={state.field} field={state.field} full={full} onAdd={visitor} />
        </section>

        <section className="prep-panel" aria-labelledby="prep-table-title">
          <h3 id="prep-table-title" className="prep-title">
            <span className="prep-step" aria-hidden="true">
              3
            </span>
            Before and after
            <span>Each rule&apos;s output, and what DupeZero compares.</span>
          </h3>
          <PreviewTable state={state} />
        </section>
      </div>

      <div className="prep-side">
        <div className="prep-panel prep-now">
          <p className="prep-status">
            {STATUS_GHOSTS.map((ghost) => (
              <span key={ghost} className="prep-ghost" aria-hidden="true">
                {ghost}
              </span>
            ))}
            <span role="status" data-testid="prep-status">
              {state.said}
            </span>
          </p>
          <div className="prep-controls">
            <Button variant="outline" onClick={playing ? stop : play} data-testid="prep-play">
              {playing ? "Stop" : "Play it for me"}
            </Button>
            <Button
              variant="ghost"
              onClick={() => {
                visitor({ type: "reset" });
              }}
            >
              Start again
            </Button>
          </div>
        </div>
        <AskAi state={state} thinking={thinking} onAsk={ask} dispatch={visitor} />
        <ApiCall state={state} />
      </div>
    </div>
  );
}
