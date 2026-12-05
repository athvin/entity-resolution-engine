"use client";

import { Check, Undo2, X } from "lucide-react";
import { useReducer, useRef } from "react";
import { flushSync } from "react-dom";

import { Button } from "@/components/ui/button";

import { type Call } from "./audit-model";
import {
  CALL_BUTTON,
  DESK_START,
  FLOOR_RANGE,
  MODES,
  POLICY_CALLS,
  answerHeadline,
  configLines,
  longestStatuses,
  modeOf,
  outcomeLabel,
  outcomeLabels,
  reduceDesk,
  rowsOf,
  switchBody,
  tallyOf,
  unaskedReason,
  type DeskAction,
  type DeskState,
  type Policy,
  type Row,
} from "./review-policy-model";
import "./review-policy.css";

const GLYPH: Record<Call, typeof Check> = { merge: Check, apart: X };
const STATUS_GHOSTS = longestStatuses();

type Dispatch = (action: DeskAction) => void;

/** The policy: the three modes, the floor, and the organisation's switch. */
function PolicyPanel({ state, dispatch }: { state: DeskState; dispatch: Dispatch }) {
  const { policy } = state;
  const deciding = policy.mode === "decide";
  return (
    <section className="policy-panel" aria-labelledby="policy-panel-title">
      <h3 id="policy-panel-title" className="policy-title">
        Review policy
        <span>The accounts dataset&apos;s, published with its config.</span>
      </h3>
      <fieldset className="policy-modes">
        <legend>What AI does with the queue</legend>
        <div className="policy-options">
          {MODES.map((mode) => {
            const id = `policy-mode-${mode.key}`;
            return (
              <span key={mode.key} className="policy-option">
                <input
                  type="radio"
                  id={id}
                  name="policy-mode"
                  value={mode.key}
                  checked={policy.mode === mode.key}
                  onChange={() => {
                    dispatch({ type: "mode", mode: mode.key });
                  }}
                />
                <label htmlFor={id}>{mode.label}</label>
              </span>
            );
          })}
        </div>
        {/* Every mode's sentence sits in one cell; the chosen one shows, so
            the panel keeps the height of the longest. */}
        <p className="policy-says">
          {MODES.map((mode) => (
            <span
              key={mode.key}
              data-shown={mode.key === policy.mode}
              aria-hidden={mode.key !== policy.mode}
            >
              {mode.says}
            </span>
          ))}
        </p>
      </fieldset>
      <div className="policy-floor" data-active={deciding}>
        <label htmlFor="policy-floor">
          <span className="policy-floor-value">
            Decide at <strong>{policy.floor}%</strong> sure or more
          </span>
          <span>The AI&apos;s confidence in its own answer, not the match score.</span>
        </label>
        <input
          id="policy-floor"
          type="range"
          min={FLOOR_RANGE.min}
          max={FLOOR_RANGE.max}
          step={1}
          value={policy.floor}
          disabled={!deciding}
          aria-valuetext={`${String(policy.floor)}% sure`}
          onChange={(event) => {
            dispatch({ type: "floor", floor: Number(event.target.value) });
          }}
        />
      </div>
      <div className="policy-switch">
        <input
          type="checkbox"
          id="policy-ai-on"
          checked={policy.aiOn}
          onChange={(event) => {
            dispatch({ type: "aiOn", on: event.target.checked });
          }}
        />
        <label htmlFor="policy-ai-on">
          AI is on for your organisation
          <span>An admin&apos;s switch in AI settings. Off, no policy runs.</span>
        </label>
      </div>
    </section>
  );
}

/** One pair in the queue: what the AI said, if it was asked, and who decided. */
function PairRow({ row, policy, dispatch }: { row: Row; policy: Policy; dispatch: Dispatch }) {
  const { pair, answered, outcome } = row;
  const label = outcomeLabel(outcome, policy.floor);
  const Glyph = outcome.by === null ? null : GLYPH[outcome.call];
  const actions = useRef<HTMLDivElement>(null);
  return (
    <li className="policy-pair" data-pair={pair.id} data-by={outcome.by ?? "waiting"}>
      <p className="policy-pair-head">
        <strong>{pair.name}</strong>
        <span>{pair.link}</span>
        <span className="policy-score" title="The match score: inside the review band">
          {pair.score}
        </span>
      </p>
      {/* The answer and the reason there is none share one cell, so the row
          keeps its height whether or not the AI was asked. */}
      <div className="policy-answer-slot">
        <p className="policy-answer" data-shown={answered}>
          <span className="policy-answer-head">{answerHeadline(pair)}</span>
          <span>{pair.ai.reason}</span>
        </p>
        <p className="policy-answer" data-kind="unasked" data-shown={!answered}>
          <span className="policy-answer-head">No AI answer</span>
          <span>{unaskedReason(policy)}</span>
        </p>
      </div>
      <div className="policy-outcome">
        <p className="policy-outcome-label">
          {outcomeLabels(pair).map((ghost) => (
            <span key={ghost} className="policy-ghost" aria-hidden="true">
              {ghost}
            </span>
          ))}
          <span className="policy-outcome-now" key={label}>
            {Glyph && <Glyph aria-hidden="true" />}
            {label}
          </span>
        </p>
        <div
          ref={actions}
          className="policy-actions"
          role="group"
          aria-label={`${pair.name}: what you can do`}
        >
          {/* The first button stays one element whatever it says, so focus
              stays on it when a press changes the row. */}
          {outcome.by === "ai" ? (
            <Button
              variant="outline"
              onClick={() => {
                dispatch({ type: "undo", pair: pair.id });
              }}
            >
              <Undo2 aria-hidden="true" />
              Undo
            </Button>
          ) : outcome.by === "you" ? (
            <Button
              variant="outline"
              onClick={() => {
                dispatch({ type: "takeBack", pair: pair.id });
              }}
            >
              <Undo2 aria-hidden="true" />
              Take back
            </Button>
          ) : (
            <Button
              variant="outline"
              onClick={() => {
                dispatch({ type: "decide", pair: pair.id, call: "merge" });
              }}
            >
              {CALL_BUTTON.merge}
            </Button>
          )}
          {outcome.by === null && (
            <Button
              variant="outline"
              onClick={() => {
                // This button leaves with the press: hand focus to the one
                // that takes the call back.
                flushSync(() => {
                  dispatch({ type: "decide", pair: pair.id, call: "apart" });
                });
                actions.current?.querySelector("button")?.focus();
              }}
            >
              {CALL_BUTTON.apart}
            </Button>
          )}
        </div>
      </div>
    </li>
  );
}

/** The policy as the API takes it, and the organisation's switch. */
function ApiCall({ state }: { state: DeskState }) {
  const lines = configLines(state.policy);
  const body = switchBody(state.policy);
  const path = (operation: string) => operation.replace("{ds}", "accounts");
  return (
    <figure className="policy-api" data-testid="policy-api">
      <figcaption>
        As API calls <span>the same policy, published as configuration, and the switch</span>
      </figcaption>
      {/* Scrolls sideways on a phone, so it takes focus and a name
          (axe: scrollable-region-focusable). */}
      <div
        className="policy-api-scroll"
        role="region"
        aria-label="The API calls this policy makes"
        tabIndex={0}
      >
        <pre>
          <code>
            <span className="policy-api-line" data-kind="request">
              {POLICY_CALLS.draft.method} {path(POLICY_CALLS.draft.operation)}
            </span>
            <span className="policy-api-line">{'{ "yaml": "'}</span>
            {lines.map((line) => (
              <span
                key={line.text}
                className="policy-api-line"
                data-changed={line.changed}
                data-elided={line.elided}
              >
                {line.text}
              </span>
            ))}
            <span className="policy-api-line">{'" }'}</span>
            <span className="policy-api-line" data-kind="request">
              {POLICY_CALLS.publish.method} {path(POLICY_CALLS.publish.operation)}
            </span>
            <span className="policy-api-line" data-kind="request" data-gap="true">
              {POLICY_CALLS.aiSettings.method} {path(POLICY_CALLS.aiSettings.operation)}
            </span>
            <span className="policy-api-line" data-changed={body.changed}>
              {body.text}
            </span>
          </code>
        </pre>
      </div>
    </figure>
  );
}

/**
 * /features/review's policy desk: the visitor sets the accounts dataset's
 * review policy (off, recommend, or decide above a confidence) and the
 * organisation's AI switch, and the review queue below shows what a run leaves
 * under them. Decided pairs say so, with the AI's reasons and an Undo; the
 * rest wait for a person, who can decide them here too. Beside it, the same
 * policy as API calls.
 *
 * Everything shown is computed by review-policy-model.ts; nothing is written
 * per state. Every control is native, so the desk works from the keyboard, and
 * every row reserves its longest label, so the page under it never moves.
 */
export function PolicyDesk() {
  const [state, dispatch] = useReducer(reduceDesk, DESK_START);
  const rows = rowsOf(state);
  const tally = tallyOf(state);
  return (
    <div className="policy-desk" data-testid="policy-desk" data-mode={state.policy.mode}>
      <div className="policy-main">
        <PolicyPanel state={state} dispatch={dispatch} />
        <section className="policy-queue" aria-labelledby="policy-queue-title">
          <h3 id="policy-queue-title" className="policy-title">
            The review queue after a run
            <span>
              The home page&apos;s three close calls, under {modeOf(state.policy.mode).label}.
            </span>
          </h3>
          <ol className="policy-pairs">
            {rows.map((row) => (
              <PairRow key={row.pair.id} row={row} policy={state.policy} dispatch={dispatch} />
            ))}
          </ol>
        </section>
      </div>
      <div className="policy-side">
        <dl className="policy-tally" data-testid="policy-tally">
          <div>
            <dt>Decided by AI</dt>
            <dd>{tally.ai}</dd>
          </div>
          <div>
            <dt>Waiting for a person</dt>
            <dd>{tally.waiting}</dd>
          </div>
          <div>
            <dt>Decided by you</dt>
            <dd>{tally.you}</dd>
          </div>
        </dl>
        <p className="policy-status">
          {STATUS_GHOSTS.map((ghost) => (
            <span key={ghost} className="policy-ghost" aria-hidden="true">
              {ghost}
            </span>
          ))}
          <span role="status" data-testid="policy-status">
            {state.said}
          </span>
        </p>
        <Button
          variant="ghost"
          className="policy-reset"
          onClick={() => {
            dispatch({ type: "reset" });
          }}
        >
          Back to the default
        </Button>
        <ApiCall state={state} />
      </div>
    </div>
  );
}
