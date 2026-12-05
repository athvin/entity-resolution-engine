"use client";

import { Sparkles } from "lucide-react";
import {
  useCallback,
  useEffect,
  useReducer,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type PointerEvent,
} from "react";

import { Button } from "@/components/ui/button";
import {
  ACCOUNTS_FOLDED,
  ATTRIBUTES,
  COLUMNS,
  DATASET,
  DESK_START,
  FILE,
  RECORD_ID,
  ROWS,
  aiQueue,
  attributeLabel,
  attributeOf,
  canAsk,
  foldSlot,
  keptColumns,
  playScript,
  plural,
  ready,
  recordIdFinding,
  recordIdLine,
  reduceDesk,
  shapesOf,
  statusOf,
  unmappedAttributes,
  type Column,
  type DeskAction,
  type Target,
} from "./mapping-model";
import "./mapping-desk.css";

/** How long each scripted step holds before the next, so it can be read. */
function holdFor(action: DeskAction): number {
  switch (action.type) {
    case "reset":
      return 0;
    case "ask":
      return 500;
    case "suggest":
      return 420;
    case "answered":
      return 700;
    case "resolve":
      return 2200;
    case "fold":
      return 1400;
    default:
      return 1300;
  }
}

/** Between AI's suggestions landing when the visitor asks. */
const ARRIVAL = 380;

function reducedMotion(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

const ROW_PITCH = 50;

/**
 * The mapping desk for /features/matching: a messy file's columns on one
 * side, the Accounts dataset's attributes on the other. The visitor drags a
 * column onto an attribute (mouse or pen), or selects one and then the other
 * (touch and keyboard), or asks AI, whose suggestions fly in one at a time,
 * each with its reason. Two columns sent to one attribute are caught, and a
 * record id that repeats is caught by the product's own check. Once it is
 * all mapped, the rows fold into the accounts they are, and the count drops.
 *
 * Every fact is in mapping-model.ts; this only draws and times it. The
 * status line is a polite live region that says each change in words, and
 * every control is a native button, so the whole desk works from the
 * keyboard: Enter picks a column up, Enter on an attribute puts it down,
 * Escape lets go.
 */
export function MappingDesk() {
  const [state, dispatch] = useReducer(reduceDesk, DESK_START);
  const [playing, setPlaying] = useState(false);
  const [shown, setShown] = useState<number>(ROWS.length);
  const root = useRef<HTMLDivElement>(null);
  const flights = useRef<HTMLDivElement>(null);
  const playTimers = useRef<number[]>([]);
  const aiTimers = useRef<number[]>([]);
  const drag = useRef<{
    column: Column;
    x: number;
    y: number;
    ghost: HTMLElement | null;
    over: Element | null;
  } | null>(null);
  const dragged = useRef(false);

  const clear = (timers: { current: number[] }) => {
    for (const timer of timers.current) window.clearTimeout(timer);
    timers.current = [];
  };

  useEffect(
    () => () => {
      clear(playTimers);
      clear(aiTimers);
    },
    [],
  );

  /** A copy of the column flies from its chip to its place: the change, shown. */
  const fly = useCallback((column: Column, target: Target) => {
    const desk = root.current;
    const layer = flights.current;
    if (!desk || !layer || reducedMotion()) return;
    const chip = desk.querySelector(`[data-column="${CSS.escape(column)}"]`);
    const slot = desk.querySelector(`[data-target="${target}"] .map-slot-value`);
    if (!chip || !slot) return;
    const base = desk.getBoundingClientRect();
    const from = chip.getBoundingClientRect();
    const to = slot.getBoundingClientRect();
    const ghost = document.createElement("span");
    ghost.className = "map-ghost";
    ghost.textContent = column;
    ghost.style.left = `${String(from.left - base.left)}px`;
    ghost.style.top = `${String(from.top - base.top)}px`;
    layer.appendChild(ghost);
    const dx = to.left - from.left;
    const dy = to.top - from.top;
    const flight = ghost.animate(
      [
        { transform: "translate(0, 0)", opacity: 1 },
        { transform: `translate(${String(dx)}px, ${String(dy)}px)`, opacity: 0.2 },
      ],
      { duration: 420, easing: "cubic-bezier(0.2, 0, 0, 1)", fill: "forwards" },
    );
    const land = () => {
      ghost.remove();
    };
    void flight.finished.then(land, land);
  }, []);

  /** Dispatch, with the flight a placement or a suggestion earns. */
  const act = useCallback(
    (action: DeskAction, withFlight = true) => {
      if (withFlight && action.type === "place") fly(action.column, action.target);
      if (withFlight && action.type === "suggest")
        fly(action.suggestion.column, action.suggestion.attribute);
      if (action.type === "reset") clear(aiTimers);
      dispatch(action);
    },
    [fly],
  );

  const stop = useCallback(() => {
    clear(playTimers);
    setPlaying(false);
  }, []);

  /** Anything the visitor does takes the controls back from "Play it for me". */
  const visitor = (action: DeskAction, withFlight = true) => {
    stop();
    act(action, withFlight);
  };

  const ask = () => {
    stop();
    const asked = reduceDesk(state, { type: "ask" });
    if (asked === state) return;
    act({ type: "ask" });
    clear(aiTimers);
    const queue = aiQueue(asked);
    // Under reduced motion they land together: nothing flies, so a stagger is only a wait.
    const gap = reducedMotion() ? 0 : ARRIVAL;
    queue.forEach((suggestion, index) => {
      aiTimers.current.push(
        window.setTimeout(
          () => {
            act({ type: "suggest", suggestion });
          },
          gap * (index + 1),
        ),
      );
    });
    aiTimers.current.push(
      window.setTimeout(
        () => {
          act({ type: "answered" });
        },
        gap * (queue.length + 1),
      ),
    );
  };

  const play = () => {
    clear(playTimers);
    clear(aiTimers);
    setPlaying(true);
    let at = 0;
    const script = playScript();
    script.forEach((action, index) => {
      at += holdFor(action);
      playTimers.current.push(
        window.setTimeout(() => {
          act(action);
          if (index === script.length - 1) setPlaying(false);
        }, at),
      );
    });
  };

  // A caught conflict takes the focus to its first answer, so the keyboard
  // is never left on a control that no longer says what is happening.
  const conflictKey = state.conflict
    ? `${state.conflict.attribute}:${state.conflict.column}`
    : null;
  useEffect(() => {
    if (conflictKey && !playing)
      root.current?.querySelector<HTMLButtonElement>('[data-resolve="keep"]')?.focus();
  }, [conflictKey, playing]);

  // The count drops from rows to accounts as they fold.
  useEffect(() => {
    if (!state.folded) {
      setShown(ROWS.length);
      return;
    }
    if (reducedMotion()) {
      setShown(ACCOUNTS_FOLDED.length);
      return;
    }
    let value = ROWS.length;
    const timer = window.setInterval(() => {
      value -= 1;
      setShown(value);
      if (value <= ACCOUNTS_FOLDED.length) window.clearInterval(timer);
    }, 140);
    return () => {
      window.clearInterval(timer);
    };
  }, [state.folded]);

  /* Pointer drag, for a mouse or a pen. A finger scrolls the page instead, and
     taps a column and then its place. */
  const onPointerDown = (event: PointerEvent<HTMLButtonElement>, column: Column) => {
    if (event.pointerType === "touch" || event.button !== 0) return;
    drag.current = { column, x: event.clientX, y: event.clientY, ghost: null, over: null };
    dragged.current = false;
    // Captured at once, so a fast move that leaves the chip still reports here.
    try {
      event.currentTarget.setPointerCapture(event.pointerId);
    } catch {
      // A pointer that is already gone cannot be captured; the click still works.
    }
  };

  const onPointerMove = (event: PointerEvent<HTMLButtonElement>) => {
    const current = drag.current;
    const desk = root.current;
    const layer = flights.current;
    if (!current || !desk || !layer) return;
    if (!current.ghost) {
      if (Math.hypot(event.clientX - current.x, event.clientY - current.y) < 5) return;
      const ghost = document.createElement("span");
      ghost.className = "map-ghost";
      ghost.dataset.dragging = "true";
      ghost.textContent = current.column;
      layer.appendChild(ghost);
      current.ghost = ghost;
      desk.dataset.dragging = current.column;
    }
    const base = desk.getBoundingClientRect();
    current.ghost.style.transform = `translate(${String(event.clientX - base.left + 8)}px, ${String(event.clientY - base.top + 8)}px)`;
    const over = document.elementFromPoint(event.clientX, event.clientY)?.closest("[data-target]");
    if (over !== current.over) {
      current.over?.removeAttribute("data-over");
      over?.setAttribute("data-over", "true");
      current.over = over ?? null;
    }
  };

  const endDrag = (commit: boolean) => {
    const current = drag.current;
    drag.current = null;
    if (!current?.ghost) return;
    // A release is followed by a click on the chip, which must not pick it up;
    // a cancelled drag is not, so it must not swallow the next real click.
    dragged.current = commit;
    current.ghost.remove();
    current.over?.removeAttribute("data-over");
    if (root.current) delete root.current.dataset.dragging;
    const target = current.over?.getAttribute("data-target") as Target | null | undefined;
    if (commit && target) visitor({ type: "place", column: current.column, target }, false);
  };

  const onChip = (column: Column) => {
    // The click that ends a drag is not a pick.
    if (dragged.current) {
      dragged.current = false;
      return;
    }
    visitor({ type: "pick", column: state.picked === column ? null : column });
  };

  const onSlot = (target: Target) => {
    if (state.picked) {
      visitor({ type: "place", column: state.picked, target });
      return;
    }
    // Nothing in hand: pick up what the slot holds, so it can be moved.
    const holder = target === RECORD_ID ? state.recordId : state.mapping[target];
    if (holder) visitor({ type: "pick", column: holder });
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "Escape") return;
    if (drag.current) {
      endDrag(false);
      return;
    }
    if (state.picked) visitor({ type: "pick", column: null });
  };

  const unsure = state.ai === "answered" ? new Set(unmappedAttributes(state)) : new Set<string>();
  const idFinding = state.recordId ? recordIdFinding(state.recordId) : null;
  const kept = keptColumns(state);

  return (
    <div
      ref={root}
      className="map-desk"
      data-testid="mapping-desk"
      data-folded={state.folded}
      data-picked={state.picked ?? undefined}
      onKeyDown={onKeyDown}
    >
      <div ref={flights} className="map-flights" aria-hidden="true" />

      <header className="map-dataset">
        <span className="map-kicker">Dataset</span>
        <strong className="map-dataset-name">{DATASET.name}</strong>
        <span className="map-dataset-promise">{DATASET.promise}</span>
        <span className="map-dataset-holds">
          Holds <strong>{DATASET.holds}</strong>
        </span>
      </header>

      <div className="map-board">
        <section className="map-file" aria-labelledby="map-file-title">
          <h3 id="map-file-title" className="map-panel-title">
            {FILE.name}
            <span>
              {FILE.via} · {plural(COLUMNS.length, "column")} · {plural(ROWS.length, "row")}
            </span>
          </h3>
          <ul className="map-columns" aria-label={`Columns in ${FILE.name}`}>
            {COLUMNS.map((column) => {
              const feeds = attributeOf(state, column);
              const names = column === state.recordId;
              const where = [feeds && attributeLabel(feeds), names && "Record id"]
                .filter(Boolean)
                .join(" · ");
              return (
                <li key={column}>
                  <button
                    type="button"
                    className="map-chip"
                    data-column={column}
                    data-mapped={Boolean(where)}
                    aria-pressed={state.picked === column}
                    aria-label={`${column}${where ? `, goes to ${where}` : ", not mapped"}`}
                    onPointerDown={(event) => {
                      onPointerDown(event, column);
                    }}
                    onPointerMove={onPointerMove}
                    onPointerUp={() => {
                      endDrag(true);
                    }}
                    onPointerCancel={() => {
                      endDrag(false);
                    }}
                    onClick={() => {
                      onChip(column);
                    }}
                  >
                    <span className="map-chip-name">{column}</span>
                    <span className="map-chip-to" aria-hidden="true">
                      {where ? `→ ${where}` : ""}
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        </section>

        <section className="map-attrs" aria-labelledby="map-attrs-title">
          <h3 id="map-attrs-title" className="map-panel-title">
            {DATASET.name}
            <span>each attribute takes one column</span>
          </h3>
          <ul className="map-slots">
            <li
              className="map-slot"
              data-target={RECORD_ID}
              data-key
              data-filled={state.recordId !== null}
              data-blocked={idFinding !== null}
            >
              <button
                type="button"
                className="map-slot-drop"
                aria-label={`Record id: ${state.recordId ?? "empty"}${
                  state.picked ? `. Put ${state.picked} here` : ""
                }`}
                aria-describedby="map-note-record-id"
                onClick={() => {
                  onSlot(RECORD_ID);
                }}
              >
                <span className="map-slot-label">Record id</span>
                <span className="map-slot-value" key={state.recordId ?? "empty"}>
                  {state.recordId ?? "Drop the column that names each row"}
                </span>
                <span className="map-slot-note" id="map-note-record-id">
                  {state.recordId
                    ? `${idFinding ? "Caught. " : ""}${recordIdLine(state.recordId)}`
                    : "Names one row; it must not repeat."}
                </span>
              </button>
              {state.recordId && (
                <button
                  type="button"
                  className="map-slot-clear"
                  aria-label={`Clear the record id, ${state.recordId}`}
                  onClick={() => {
                    visitor({ type: "clearRecordId" });
                  }}
                >
                  ×
                </button>
              )}
            </li>
            {ATTRIBUTES.map(({ key, label }) => {
              const column = state.mapping[key];
              const reason = state.reasons[key];
              const conflict = state.conflict?.attribute === key ? state.conflict : null;
              const note = conflict
                ? `Caught: ${conflict.column} too? One column only.`
                : reason
                  ? `AI: ${reason}`
                  : unsure.has(key)
                    ? "Left for you."
                    : "";
              return (
                <li
                  key={key}
                  className="map-slot"
                  data-target={key}
                  data-filled={Boolean(column)}
                  data-ai={Boolean(reason)}
                  data-conflict={Boolean(conflict)}
                  data-left={unsure.has(key)}
                >
                  <button
                    type="button"
                    className="map-slot-drop"
                    aria-label={`${label}: ${column ?? "empty"}${
                      state.picked ? `. Put ${state.picked} here` : ""
                    }`}
                    aria-describedby={`map-note-${key}`}
                    onClick={() => {
                      onSlot(key);
                    }}
                  >
                    <span className="map-slot-label">{label}</span>
                    <span className="map-slot-value" key={column ?? "empty"}>
                      {column ?? "Drop a column"}
                      {conflict && <span className="map-slot-rival"> + {conflict.column}</span>}
                    </span>
                    <span className="map-slot-note" id={`map-note-${key}`}>
                      {note}
                    </span>
                  </button>
                  {column && (
                    <button
                      type="button"
                      className="map-slot-clear"
                      aria-label={`Unmap ${column} from ${label}`}
                      onClick={() => {
                        visitor({ type: "unmap", attribute: key });
                      }}
                    >
                      ×
                    </button>
                  )}
                </li>
              );
            })}
          </ul>
        </section>
      </div>

      <div className="map-controls">
        <div className="map-actions">
          <Button onClick={ask} disabled={!canAsk(state) || playing} data-testid="mapping-ask-ai">
            <Sparkles aria-hidden="true" />
            {state.ai === "asking" ? "Suggesting…" : "Suggest with AI"}
          </Button>
          <Button variant="outline" onClick={playing ? stop : play}>
            {playing ? "Stop" : "Play it for me"}
          </Button>
          <Button
            variant="ghost"
            onClick={() => {
              visitor({ type: "reset" });
            }}
          >
            Start over
          </Button>
        </div>
        <p className="map-ai-privacy">
          AI is sent column names and value shapes ({shapesOf("Web")[0]}, {shapesOf("Ph#")[0]}),
          never a value, and only when AI is on for your organisation.
        </p>
        <p className="map-status" role="status" data-testid="mapping-status">
          {statusOf(state)}
        </p>
        <div className="map-resolve" role="group" aria-label="Settle the caught mapping">
          {state.conflict && (
            <>
              <Button
                data-resolve="keep"
                onClick={() => {
                  visitor({ type: "resolve", use: "kept" });
                }}
              >
                Keep {state.mapping[state.conflict.attribute]}
              </Button>
              <Button
                variant="outline"
                onClick={() => {
                  visitor({ type: "resolve", use: "dropped" });
                }}
              >
                Use {state.conflict.column} instead
              </Button>
            </>
          )}
        </div>
      </div>

      <section className="map-fold" aria-labelledby="map-fold-title">
        <div className="map-fold-head">
          <h3 id="map-fold-title" className="map-panel-title">
            Rows into accounts
            <span>
              {FILE.name} into {DATASET.name}
            </span>
          </h3>
          <p className="map-count" aria-hidden="true">
            <strong>{shown}</strong>
            <span>{state.folded && shown === ACCOUNTS_FOLDED.length ? "accounts" : "rows"}</span>
          </p>
          <Button
            onClick={() => {
              visitor({ type: "fold" });
            }}
            disabled={!ready(state) || state.folded}
            data-testid="mapping-fold"
          >
            Find the accounts
          </Button>
        </div>
        <div
          className="map-rows-frame"
          style={
            {
              "--pitch": `${String(ROW_PITCH)}px`,
              "--rows": ROWS.length,
              "--groups": ACCOUNTS_FOLDED.length,
            } as CSSProperties
          }
        >
          <ol className="map-rows" aria-label={`Rows in ${FILE.name}`}>
            {ROWS.map((row, index) => {
              const { group, member } = foldSlot(index);
              const account = ACCOUNTS_FOLDED[group];
              return (
                <li
                  key={row.cells["Acct ID"]}
                  className="map-row"
                  data-lead={member === 0}
                  style={{ "--row": index, "--group": group, "--member": member } as CSSProperties}
                >
                  <span className="map-row-id">{row.cells["Acct ID"]}</span>
                  <span className="map-row-name">{row.cells["Acct Name"]}</span>
                  <span className="map-row-city">{row.cells.Locality}</span>
                  {member === 0 && account && (
                    <span className="map-row-account" data-testid="mapping-account">
                      {account.entity} · {plural(account.rows.length, "row")}
                    </span>
                  )}
                </li>
              );
            })}
          </ol>
          {/* Hidden (visibility, so out of the tab order and the tree) until
              the rows have folded and left its space empty. */}
          <div className="map-payoff" data-testid="mapping-payoff">
            <p>
              <strong>
                {plural(ROWS.length, "row")} → {plural(ACCOUNTS_FOLDED.length, "account")}.
              </strong>{" "}
              {kept.length > 0 &&
                `${kept.join(" and ")} ${kept.length === 1 ? "is" : "are"} not mapped: kept with each record, not dropped.`}
            </p>
            <a className="story-text-link" href="#scored">
              How each pair is decided
            </a>
          </div>
        </div>
      </section>
    </div>
  );
}
