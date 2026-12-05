"use client";

import { useRef, type CSSProperties, type ReactNode } from "react";
import { Check, CheckCheck, CircleSlash, Merge, Split, Undo2 } from "lucide-react";

import { Button } from "@/components/ui/button";

import {
  AI_CONFIDENT,
  AUDIT_STEPS,
  CALL_LABEL,
  CLOSE_PROBABILITY,
  CLOSE_SCORE,
  GREY_PAIRS,
  MODE_LABEL,
  QUEUE_RECORDS,
  RECORD,
  RULE_LABEL,
  WRONG_SCORE,
  ZONE_PAIRS,
  ZONE_WIDTHS,
  callOn,
  confidentPending,
  creditFor,
  entitiesAt,
  entityCount,
  explainScore,
  historyAt,
  isConfident,
  longestHistory,
  nextRunAt,
  pendingPairs,
  percent,
  recommendationHeadline,
  rulesAt,
  stepOf,
  withUsualCalls,
  zonePosition,
  type AuditScene,
  type AuditState,
  type Call,
  type Entity,
  type GreyPair,
  type Mode,
  type PairId,
  type RecordKey,
  type Rule,
} from "./audit-model";
import { MERIDIAN_ENTITY, MERIDIAN_LTD_ENTITY, MERIDIAN_THRESHOLDS } from "./meridian";
import { decide } from "./score";
import "./audit-desk.css";

/** The entity the unmerged record becomes: drawn in every state, so the shot keeps its height. */
const SPLIT: Entity = { id: MERIDIAN_LTD_ENTITY, name: RECORD.ltd.name, members: ["ltd"] };
/** The longest the history gets, held invisibly so its card never grows. */
const FULL_HISTORY = longestHistory();
/** The rule an unmerge writes, held in place before it is written. */
const UNMERGE_RULE: Rule = { kind: "never", a: "ltd", b: "salesforce", why: "your unmerge" };

/** Which in-stage control "Play it for me" is about to press. */
export type AuditPress = "ai" | "accept" | Call | "tick" | "unmerge" | null;

const { review, autoJoin } = MERIDIAN_THRESHOLDS;

/** The window's title per moment: the app moving from the run to the queue to a record. */
const TITLES: Record<AuditScene, string> = {
  zone: "Accounts · this run",
  call: "Accounts · review queue",
  called: "Accounts · review queue",
  audit: `Records · ${MERIDIAN_ENTITY}`,
  unmerged: `Records · ${MERIDIAN_ENTITY}`,
  holds: "Accounts · the next run",
};

const plural = (count: number, word: string) => `${String(count)} ${word}${count === 1 ? "" : "s"}`;

/**
 * Only the current shot is shown, and it is the only one a keyboard or a
 * screen reader can reach. The others keep their place in the grid, so the
 * window never changes height as the film cuts between them.
 */
function Shot({
  name,
  active,
  className,
  children,
}: {
  name: string;
  active: boolean;
  className: string;
  children: ReactNode;
}) {
  return (
    <div
      className={`audit-shot ${className}`}
      data-shot={name}
      data-active={active}
      aria-hidden={!active}
      inert={!active}
    >
      {children}
    </div>
  );
}

/** Step 1: the run's pairs settle onto the scale, and three wait in the middle. */
function ZoneShot({ active }: { active: boolean }) {
  return (
    <Shot name="zone" active={active} className="audit-zone">
      <p className="audit-kicker">Candidate pairs, by score</p>
      <div
        className="audit-zone-strip"
        style={
          {
            "--separate": ZONE_WIDTHS.separate,
            "--review": ZONE_WIDTHS.review,
            "--meridian": zonePosition(CLOSE_PROBABILITY),
          } as CSSProperties
        }
      >
        <div className="audit-zone-field" aria-hidden="true">
          <span className="audit-zone-band" />
          {ZONE_PAIRS.map((pair, index) => (
            <span
              key={pair.p}
              className="audit-zone-dot"
              data-zone={decide(pair.p, MERIDIAN_THRESHOLDS)}
              data-meridian={pair.meridian || undefined}
              style={
                {
                  "--x": zonePosition(pair.p),
                  "--lane": pair.meridian ? 1 : index % 3,
                  "--i": index,
                } as CSSProperties
              }
            />
          ))}
        </div>
        <p className="audit-zone-callout">
          Salesforce ↔ API · <strong>{CLOSE_SCORE}</strong>
        </p>
        <div className="audit-zone-track" aria-hidden="true">
          <span data-zone="separate" />
          <span data-zone="review" />
          <span data-zone="join" />
        </div>
        <div className="audit-zone-ticks">
          <span>{review.toFixed(2)}</span>
          <span>{autoJoin.toFixed(2)}</span>
        </div>
        <dl className="audit-zone-legend">
          <div>
            <dt>Stays apart</dt>
            <dd>Under {review.toFixed(2)}: the records stay separate.</dd>
          </div>
          <div>
            <dt>You decide</dt>
            <dd>
              {review.toFixed(2)} to {autoJoin.toFixed(2)}: the pair waits for your call. AI can
              recommend one.
            </dd>
          </div>
          <div>
            <dt>Joins</dt>
            <dd>{autoJoin.toFixed(2)} and over: the records merge on their own.</dd>
          </div>
        </dl>
      </div>
      <p className="audit-zone-note">
        Most pairs decide themselves. The three in your review band wait for your call.
      </p>
    </Shot>
  );
}

/** The rule a call writes, as its row in the queue's list names it. */
const RULE_KIND = { merge: "= Always match", apart: "⊘ Never match" } as const;
/** The longest credit a row can carry, held invisibly so every row keeps one height. */
const LONGEST_CREDIT = (["accepted", "overridden", null] as const)
  .map((ai) => creditFor({ pair: "meridian", call: "merge", ai }))
  .reduce((a, b) => (b.length > a.length ? b : a));

/** A slot's pair: its company, then which two records (dropped on a phone). */
function SlotPair({ pair }: { pair: GreyPair }) {
  return (
    <span className="audit-slot-pair">
      {pair.name}
      <span className="audit-slot-link"> · {pair.link}</span>
    </span>
  );
}

/** Whether the AI's recommendation on the top pair is this call. */
function recommends(state: AuditState, pair: GreyPair | undefined, call: Call): boolean {
  return state.mode === "ai" && pair !== undefined && isConfident(pair) && pair.ai.verdict === call;
}

/**
 * Step 2: the review queue. The pairs wait in a stack, the two large controls
 * under it decide the pair on top, and every call writes its rule into the
 * list beside it, where it can be taken back. With AI helping, each pair
 * carries a recommendation the person accepts or overrides; the pair the AI
 * is not sure about stays with them. Nothing is written without a press.
 */
function CallShot({
  active,
  state,
  ready,
  onMode,
  onDecide,
  onAccept,
  onTakeBack,
}: {
  active: boolean;
  state: AuditState;
  ready: boolean;
  onMode: (mode: Mode) => void;
  onDecide: (pair: PairId, call: Call) => void;
  onAccept: () => void;
  onTakeBack: (pair: PairId) => void;
}) {
  const controls = useRef<HTMLDivElement>(null);
  const pending = pendingPairs(state);
  const [top] = pending;
  const confident = confidentPending(state);
  const count = entityCount(state);
  // A control that disappears takes the keyboard's place with it, so after a
  // take-back or an accept the focus goes to the call the visitor makes next.
  const refocus = () => {
    requestAnimationFrame(() => {
      controls.current?.querySelector<HTMLButtonElement>('[data-call="merge"]')?.focus();
    });
  };
  const callButton = (call: Call) => (
    <Button
      size="lg"
      variant={recommends(state, top, call) ? "default" : "outline"}
      className="audit-call-button"
      data-call={call}
      data-recommended={recommends(state, top, call) || undefined}
      data-press-target={call}
      aria-disabled={top ? undefined : true}
      aria-describedby={top ? `audit-why-${top.id}` : undefined}
      onClick={() => {
        if (top) onDecide(top.id, call);
      }}
    >
      {call === "merge" ? <Merge aria-hidden="true" /> : <CircleSlash aria-hidden="true" />}
      {CALL_LABEL[call]}
    </Button>
  );
  return (
    <Shot name="call" active={active} className="audit-call">
      <div className="audit-queue-head">
        <p className="audit-queue">
          <strong>Review queue</strong>
          <span className="audit-queue-count">
            {pending.length} of {GREY_PAIRS.length} waiting
          </span>
        </p>
        {/* The switch's words stay in place from the server render on, and a
            button is laid over each once it can do something, as the rail's. */}
        <div className="audit-mode" role="group" aria-label="Who makes the call">
          {(["you", "ai"] as const).map((mode) => (
            <span
              key={mode}
              className="audit-mode-option"
              data-on={state.mode === mode}
              data-press-target={mode === "ai" ? "ai" : undefined}
            >
              <span aria-hidden={ready || undefined}>{MODE_LABEL[mode]}</span>
              {ready && (
                <button
                  type="button"
                  className="audit-mode-hit"
                  aria-pressed={state.mode === mode}
                  aria-label={MODE_LABEL[mode]}
                  onClick={() => {
                    onMode(mode);
                  }}
                />
              )}
            </span>
          ))}
        </div>
      </div>
      <div className="audit-queue-grid">
        <div className="audit-queue-main">
          <div className="audit-stack">
            <div className="audit-clear" aria-hidden={pending.length > 0}>
              <Check aria-hidden="true" />
              <strong>Queue clear</strong>
              <span>{state.calls.length} rules written. Any call can still be taken back.</span>
            </div>
            {GREY_PAIRS.map((pair, index) => {
              const depth = pending.indexOf(pair);
              const made = callOn(state, pair.id);
              return (
                <article
                  key={pair.id}
                  className="audit-stack-card"
                  data-pair={pair.id}
                  data-depth={depth < 0 ? undefined : depth}
                  data-gone={made?.call}
                  aria-hidden={depth !== 0}
                  aria-label={`${pair.name}, pair ${String(index + 1)} of ${String(GREY_PAIRS.length)}`}
                  style={{ "--depth": Math.max(depth, 0) } as CSSProperties}
                >
                  <div className="audit-stack-face">
                    <p className="audit-pair-meta">
                      <span className="audit-pair-score">{pair.score}</span>
                      <span>{pair.evidence}</span>
                    </p>
                    <ul className="audit-pair-records">
                      {pair.records.map((record) => (
                        <li key={record.entity}>
                          <span className="audit-pair-source">{record.source}</span>
                          <strong>{record.name}</strong>
                          <span className="audit-pair-detail">{record.detail}</span>
                          <span className="audit-pair-entity">{record.entity}</span>
                        </li>
                      ))}
                    </ul>
                    {/* Both readings sit in one cell, so turning AI on changes
                        what the card says and never how tall it is. */}
                    <div className="audit-why" id={`audit-why-${pair.id}`}>
                      <p data-for="you" aria-hidden={state.mode !== "you"}>
                        {explainScore(pair)}
                      </p>
                      <p
                        data-for="ai"
                        data-verdict={pair.ai.verdict}
                        aria-hidden={state.mode !== "ai"}
                      >
                        <strong>{recommendationHeadline(pair)}</strong>
                        <span>{pair.ai.reason}</span>
                      </p>
                    </div>
                  </div>
                </article>
              );
            })}
          </div>
          <div
            ref={controls}
            className="audit-calls"
            role="group"
            aria-label={top ? `Your call on ${top.name}` : "The review queue is clear"}
          >
            {ready && (
              <>
                {callButton("merge")}
                {callButton("apart")}
              </>
            )}
          </div>
          <div className="audit-assist" data-mode={state.mode}>
            <p data-for="you" aria-hidden={state.mode !== "you"}>
              <strong>{MODE_LABEL.ai}</strong> puts a recommendation on each pair. You still decide.
            </p>
            {/* The button's slot is in the server render and in both modes, so
                hydrating or turning AI on never changes the row's height. */}
            <div data-for="ai" aria-hidden={state.mode !== "ai"}>
              <span className="audit-accept-slot">
                {ready && (
                  <Button
                    variant="outline"
                    className="audit-accept"
                    data-press-target="accept"
                    aria-disabled={confident.length === 0 || undefined}
                    aria-describedby="audit-confident"
                    onClick={() => {
                      if (confident.length === 0) return;
                      onAccept();
                      refocus();
                    }}
                  >
                    <CheckCheck aria-hidden="true" />
                    {confident.length > 0
                      ? `Accept ${String(confident.length)} confident`
                      : "None confident left"}
                  </Button>
                )}
              </span>
              <span id="audit-confident" className="audit-confident">
                Confident is {percent(AI_CONFIDENT)} sure or more. The rest stay with you.
              </span>
            </div>
          </div>
        </div>
        <div className="audit-ledger">
          <div className="audit-count">
            <p className="audit-kicker">Entities</p>
            <strong key={count} className="audit-count-value">
              {count}
            </strong>
            <span>from {QUEUE_RECORDS} records</span>
          </div>
          <div className="audit-ledger-rules">
            <p className="audit-kicker">Rules written</p>
            <ul>
              {GREY_PAIRS.map((pair) => {
                const made = callOn(state, pair.id);
                return (
                  <li key={pair.id} data-slot={pair.id} data-made={made?.call}>
                    {/* Both shapes a slot can take, at their longest, held
                        invisibly in its cell with the same type as the real
                        ones: the slot is as tall as either will ever be. */}
                    <span className="audit-slot-ghost" aria-hidden="true">
                      <span className="audit-slot-head audit-rule-kind">{RULE_KIND.apart}</span>
                      <SlotPair pair={pair} />
                      <small>{LONGEST_CREDIT}</small>
                    </span>
                    <span className="audit-slot-ghost" aria-hidden="true">
                      <span className="audit-slot-head">Waiting for a call</span>
                      <SlotPair pair={pair} />
                    </span>
                    {made ? (
                      <span className="audit-slot-rule">
                        <span className="audit-slot-head audit-rule-kind">
                          {RULE_KIND[made.call]}
                        </span>
                        <SlotPair pair={pair} />
                        <small>{creditFor(made)}</small>
                      </span>
                    ) : (
                      <span className="audit-slot-empty">
                        <span className="audit-slot-head">Waiting for a call</span>
                        <SlotPair pair={pair} />
                      </span>
                    )}
                    {ready && made && (
                      <Button
                        variant="ghost"
                        className="audit-takeback"
                        aria-label={`Take back the call on ${pair.name}`}
                        onClick={() => {
                          onTakeBack(pair.id);
                          refocus();
                        }}
                      >
                        <Undo2 aria-hidden="true" />
                        <span>Take back</span>
                      </Button>
                    )}
                  </li>
                );
              })}
            </ul>
          </div>
        </div>
      </div>
    </Shot>
  );
}

/** Step 3: E-1042's record view, a member that does not belong, and the unmerge. */
function AuditShot({
  active,
  state,
  ready,
  onTick,
  onUnmerge,
}: {
  active: boolean;
  state: AuditState;
  ready: boolean;
  onTick: (ticked: boolean) => void;
  onUnmerge: () => void;
}) {
  const [entity] = entitiesAt(state);
  const leaving = state.scene === "unmerged";
  // Four rows in every state, so the shot keeps one height (the window is as
  // tall as its tallest shot, and the page must not move under a reader).
  // The London row is always drawn, and stays while it leaves so it can be
  // seen going. The API row holds its place, unseen at the end of the list,
  // whenever it is not a member: before the call, or after "Not a match".
  const apiJoined = entity.members.includes("api");
  const rows: RecordKey[] = apiJoined
    ? ["salesforce", "csv", "api", "ltd"]
    : ["salesforce", "csv", "ltd", "api"];
  const count = entity.members.length;
  // Both rules are always drawn for the same reason: the review call (the
  // usual one until it is made) and the unmerge's, shown once it is written.
  const written = rulesAt({ ...state, calls: withUsualCalls(state) });
  const shown = rulesAt(state);
  return (
    <Shot name="audit" active={active} className="audit-record">
      <p className="audit-later">
        <span>A week later</span>A CSV import added {RECORD.ltd.name}. It joined on its own:{" "}
        {WRONG_SCORE} is over your {autoJoin.toFixed(2)} line.
      </p>
      <div className="audit-record-grid">
        <div className="audit-record-side">
          <div className="audit-golden">
            <span className="audit-golden-eyebrow">Golden record · {MERIDIAN_ENTITY}</span>
            <strong>{entity.name}</strong>
            <span>{plural(count, "source record")}</span>
          </div>
          <div className="audit-rules">
            <p className="audit-kicker">Rules</p>
            <ul>
              {[...written, ...(written.length < 2 ? [UNMERGE_RULE] : [])].map((rule) => (
                <li
                  key={`${rule.kind}-${rule.a}-${rule.b}`}
                  data-kind={rule.kind}
                  data-new={rule.why === "your unmerge" || undefined}
                  data-pending={
                    !shown.some((made) => made.a === rule.a && made.b === rule.b) || undefined
                  }
                  aria-hidden={!shown.some((made) => made.a === rule.a && made.b === rule.b)}
                >
                  <span className="audit-rule-kind">
                    {rule.kind === "always" ? "= Always match" : "⊘ Never match"}
                  </span>
                  <span>
                    {RULE_LABEL[rule.a]} ↔ {RULE_LABEL[rule.b]}
                  </span>
                  <small>{rule.why}</small>
                </li>
              ))}
            </ul>
          </div>
        </div>
        <div className="audit-members">
          <div className="audit-members-head">
            <strong>Members</strong>
            {ready && (
              <Button
                variant="outline"
                className="audit-unmerge"
                data-press-target="unmerge"
                disabled={!state.ticked || leaving}
                onClick={onUnmerge}
              >
                <Split aria-hidden="true" />
                Unmerge {state.ticked && !leaving ? "1 " : ""}selected
              </Button>
            )}
          </div>
          <ul>
            {rows.map((key) => {
              const record = RECORD[key];
              const body = (
                <>
                  <span className="audit-member-source">{record.source}</span>
                  <strong className="audit-member-name">{record.name}</strong>
                  <span className="audit-member-address">{record.address}</span>
                </>
              );
              if (key !== "ltd")
                return (
                  <li
                    key={key}
                    data-member={key}
                    data-ghost={(key === "api" && !apiJoined) || undefined}
                    aria-hidden={(key === "api" && !apiJoined) || undefined}
                  >
                    <span className="audit-member-row">
                      <span className="audit-member-box" aria-hidden="true" />
                      {body}
                    </span>
                  </li>
                );
              return (
                <li key={key} data-member={key} data-flag data-leaving={leaving || undefined}>
                  {/* A label from the server render on, so hydration swaps only
                      the small box for the checkbox, never the row. */}
                  <label className="audit-member-row audit-member-pick">
                    {ready ? (
                      <input
                        type="checkbox"
                        data-press-target="tick"
                        checked={state.ticked}
                        disabled={leaving}
                        onChange={(event) => {
                          onTick(event.target.checked);
                        }}
                      />
                    ) : (
                      <span className="audit-member-box" aria-hidden="true" />
                    )}
                    {body}
                  </label>
                  <span className="audit-flag">
                    <span className="audit-flag-mark" aria-hidden="true">
                      ⚑
                    </span>
                    Doesn’t belong: the account number, name and email agree, but it is a different
                    company.
                  </span>
                  <span className="audit-applied" aria-hidden={!leaving}>
                    <span>
                      Unmerge applied — 1 never-match rule written. The split lands with the
                      reconcile job.
                    </span>
                    <span className="audit-reconcile">
                      <span>Reconcile</span>
                      <span className="audit-reconcile-bar">
                        <span />
                      </span>
                    </span>
                  </span>
                </li>
              );
            })}
          </ul>
        </div>
      </div>
    </Shot>
  );
}

function EntityCard({ entity }: { entity: Entity }) {
  return (
    <div className="audit-entity" data-entity={entity.id}>
      <span className="audit-entity-id">{entity.id}</span>
      <strong>{entity.name}</strong>
      <span>{plural(entity.members.length, "source record")}</span>
      <span className="audit-corrected">
        <Check aria-hidden="true" />
        Corrected
      </span>
    </div>
  );
}

/** Step 4: the next run scores the pairs the same, and the rules decide. */
function HoldsShot({ active, state }: { active: boolean; state: AuditState }) {
  const [kept] = entitiesAt(state);
  return (
    <Shot name="holds" active={active} className="audit-holds">
      <div className="audit-entities">
        <EntityCard entity={kept} />
        <span className="audit-never">
          <span aria-hidden="true">⊘</span> Never match
        </span>
        <EntityCard entity={SPLIT} />
      </div>
      <div className="audit-next">
        <p className="audit-kicker">The next run</p>
        <ul>
          {nextRunAt(state).map((row) => (
            <li key={row.pair} data-kind={row.kind}>
              <span className="audit-next-pair">{row.pair}</span>
              <span className="audit-next-score">{row.score}</span>
              <span className="audit-next-outcome">
                <span aria-hidden="true">{row.kind === "never" ? "⊘" : "="}</span> {row.outcome}
              </span>
            </li>
          ))}
        </ul>
        <p className="audit-next-note">The scores did not change. Your rules decided.</p>
      </div>
    </Shot>
  );
}

/**
 * The home audit's stage: a miniature DupeZero window that cuts from the
 * run's scale to the review queue, to a record's members, to the next run,
 * with the record's history filling in beside it. Presentation only; the
 * timing and the state live in AuditStory (demo/audit-story.tsx), and every
 * fact on it comes from audit-model.ts.
 *
 * Grayscale except the audit's own exception: the member that does not
 * belong is ringed in `--story-flag`, the two corrected entities are marked in
 * `--story-corrected`, and each carries the same meaning in words.
 */
export function AuditDesk({
  state,
  ready,
  press,
  segment,
  onMode,
  onDecide,
  onAccept,
  onTakeBack,
  onTick,
  onUnmerge,
  onJump,
}: {
  state: AuditState;
  /** False until hydration: controls that need JavaScript render only then. */
  ready: boolean;
  press: AuditPress;
  /** How long the current moment plays, in ms, so a press lands at its end. */
  segment: number;
  onMode: (mode: Mode) => void;
  onDecide: (pair: PairId, call: Call) => void;
  onAccept: () => void;
  onTakeBack: (pair: PairId) => void;
  onTick: (ticked: boolean) => void;
  onUnmerge: () => void;
  onJump: (step: number) => void;
}) {
  const step = stepOf(state.scene);
  const history = historyAt(state);
  return (
    <div
      className="audit-desk"
      data-scene={state.scene}
      data-mode={state.mode}
      data-press={press ?? undefined}
      style={{ "--step": step, "--audit-segment": `${String(segment)}ms` } as CSSProperties}
    >
      <div className="audit-rail">
        <ol aria-label="The audit, step by step">
          {AUDIT_STEPS.map((item, index) => {
            const content = (
              <>
                <span className="audit-rail-index" aria-hidden="true">
                  {index < step ? <Check /> : index + 1}
                </span>
                <span className="audit-rail-label" data-length="long">
                  {item.label}
                </span>
                <span className="audit-rail-label" data-length="short">
                  {item.short}
                </span>
              </>
            );
            const current = index === step ? "step" : undefined;
            // The step's words stay in place from the server render on, and the
            // button is laid over them once it can do something. Swapping one
            // element for another here moved WebKit readers parked at the foot
            // of the page (the swap briefly removes a line of the layout).
            return (
              <li key={item.label}>
                <span
                  className="audit-rail-item"
                  aria-current={current}
                  aria-hidden={ready || undefined}
                >
                  {content}
                </span>
                {ready && (
                  <button
                    type="button"
                    className="audit-rail-hit"
                    aria-current={current}
                    aria-label={`Step ${String(index + 1)}: ${item.label}`}
                    onClick={() => {
                      onJump(index);
                    }}
                  />
                )}
              </li>
            );
          })}
        </ol>
        <span className="audit-rail-light" aria-hidden="true" />
      </div>
      <div className="audit-body">
        <div className="audit-window">
          <p className="audit-window-bar">
            <span className="audit-window-dots" aria-hidden="true" />
            <strong>{TITLES[state.scene]}</strong>
          </p>
          <div className="audit-shots">
            <ZoneShot active={step === 0} />
            <CallShot
              active={step === 1}
              state={state}
              ready={ready}
              onMode={onMode}
              onDecide={onDecide}
              onAccept={onAccept}
              onTakeBack={onTakeBack}
            />
            <AuditShot
              active={step === 2}
              state={state}
              ready={ready}
              onTick={onTick}
              onUnmerge={onUnmerge}
            />
            <HoldsShot active={step === 3} state={state} />
          </div>
        </div>
        <aside className="audit-history" aria-labelledby="audit-history-title">
          <h3 id="audit-history-title">History</h3>
          {/* The longest record it can hold sits invisibly in the same cell, so
              the card is as tall as it will ever be and nothing below it moves. */}
          <div className="audit-history-frame">
            <ol className="audit-history-ghost" aria-hidden="true">
              {FULL_HISTORY.map((entry) => (
                <li key={entry.who + entry.what}>
                  <span className="audit-history-who">{entry.who}</span>
                  {entry.what}
                </li>
              ))}
            </ol>
            {history.length === 0 ? (
              <p className="audit-history-empty">No decisions yet — make the first call.</p>
            ) : (
              <ol>
                {history.map((entry) => (
                  <li key={entry.who + entry.what}>
                    <span className="audit-history-who">{entry.who}</span>
                    {entry.what}
                  </li>
                ))}
              </ol>
            )}
          </div>
        </aside>
      </div>
    </div>
  );
}
