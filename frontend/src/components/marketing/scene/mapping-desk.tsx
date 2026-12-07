"use client";

import { CircleAlert, FileText, Sparkles } from "lucide-react";
import {
  Fragment,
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
  ATTRIBUTES,
  DATASET,
  DESK_START,
  FILES,
  RECORD_ID,
  SHOWN_ROWS,
  accountsOf,
  analysisSteps,
  attributeLabel,
  attributeOf,
  canAsk,
  foldSlot,
  grainChecks,
  grainWarning,
  keptColumns,
  otherFile,
  playScript,
  plural,
  ready,
  recordIdFinding,
  recordIdLine,
  reduceDesk,
  shapesOf,
  shownRows,
  statusOf,
  unmappedAttributes,
  type Column,
  type DeskAction,
  type FileKey,
  type Target,
} from "./mapping-model";
import "./mapping-desk.css";

/** How long each scripted step holds before the next, so it can be read. */
function holdFor(action: DeskAction, previous: DeskAction | undefined): number {
  switch (action.type) {
    case "reset":
      return 0;
    case "file":
      // The grain warning is the longest thing on the desk: give it time.
      return previous?.type === "file" ? 5200 : 600;
    case "ask":
      return 1200;
    case "suggestKey":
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

/** Between the analysis' suggestions landing when the visitor asks. */
const ARRIVAL = 380;

function reducedMotion(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

const ROW_PITCH = 50;

/** The product's sentence, with its backticked names set as code. */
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

type Drag = {
  kind: "column" | "file";
  value: string;
  x: number;
  y: number;
  ghost: HTMLElement | null;
  over: Element | null;
};

/**
 * The mapping desk for /features/matching: a file's columns on one side, the
 * Accounts dataset's attributes on the other. The visitor drags a column onto
 * an attribute (mouse or pen), or selects one and then the other (touch and
 * keyboard), or asks AI, whose analysis proposes the record id and fills the
 * mapping one suggestion at a time, each with its reason. Two columns sent to
 * one attribute are caught, a record id that repeats is caught by the
 * product's own check, and a contacts file dropped on the desk is caught by
 * the grain check, which names the column that repeats and the person columns.
 * Once it is all mapped, the rows fold into the accounts they are.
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
  const file = FILES[state.file];
  const rows = shownRows(state.file);
  const accounts = accountsOf(state.file);
  const [shown, setShown] = useState<number>(file.rows.length);
  const root = useRef<HTMLDivElement>(null);
  const flights = useRef<HTMLDivElement>(null);
  const playTimers = useRef<number[]>([]);
  const aiTimers = useRef<number[]>([]);
  const drag = useRef<Drag | null>(null);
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

  /** A copy flies from where it is to where it lands: the change, shown. */
  const flyBetween = useCallback((label: string, fromSelector: string, toSelector: string) => {
    const desk = root.current;
    const layer = flights.current;
    if (!desk || !layer || reducedMotion()) return;
    const chip = desk.querySelector(fromSelector);
    const slot = desk.querySelector(toSelector);
    if (!chip || !slot) return;
    const base = desk.getBoundingClientRect();
    const from = chip.getBoundingClientRect();
    const to = slot.getBoundingClientRect();
    const ghost = document.createElement("span");
    ghost.className = "map-ghost";
    ghost.textContent = label;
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

  const fly = useCallback(
    (column: Column, target: Target) => {
      flyBetween(
        column,
        `[data-column="${CSS.escape(column)}"]`,
        `[data-target="${target}"] .map-slot-value`,
      );
    },
    [flyBetween],
  );

  /** Dispatch, with the flight a placement, a suggestion or a dropped file earns. */
  const act = useCallback(
    (action: DeskAction, withFlight = true) => {
      if (withFlight && action.type === "place") fly(action.column, action.target);
      if (withFlight && action.type === "suggest")
        fly(action.suggestion.column, action.suggestion.attribute);
      if (withFlight && action.type === "suggestKey") fly(action.key.column, RECORD_ID);
      if (withFlight && action.type === "file")
        flyBetween(FILES[action.file].name, `[data-file="${action.file}"]`, "#map-file-title");
      if (action.type === "reset" || action.type === "file") clear(aiTimers);
      dispatch(action);
    },
    [fly, flyBetween],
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
    if (!canAsk(state)) return;
    clear(aiTimers);
    const [first, ...rest] = analysisSteps(state);
    if (!first) return;
    act(first);
    // Under reduced motion they land together: nothing flies, so a stagger is only a wait.
    const gap = reducedMotion() ? 0 : ARRIVAL;
    rest.forEach((action, index) => {
      aiTimers.current.push(
        window.setTimeout(
          () => {
            act(action);
          },
          gap * (index + 1),
        ),
      );
    });
  };

  const play = () => {
    clear(playTimers);
    clear(aiTimers);
    setPlaying(true);
    let at = 0;
    const script = playScript();
    script.forEach((action, index) => {
      at += holdFor(action, script[index - 1]);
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
  const total = file.rows.length;
  const groups = accounts.length;
  useEffect(() => {
    if (!state.folded) {
      setShown(total);
      return;
    }
    if (reducedMotion()) {
      setShown(groups);
      return;
    }
    let value = total;
    // About a second however many rows there are.
    const timer = window.setInterval(
      () => {
        value -= 1;
        setShown(value);
        if (value <= groups) window.clearInterval(timer);
      },
      Math.max(45, Math.round(1100 / Math.max(1, total - groups))),
    );
    return () => {
      window.clearInterval(timer);
    };
  }, [state.folded, total, groups]);

  /* Pointer drag, for a mouse or a pen. A finger scrolls the page instead, and
     taps a column and then its place, or taps the file to drop it. */
  const onPointerDown = (
    event: PointerEvent<HTMLButtonElement>,
    kind: Drag["kind"],
    value: string,
  ) => {
    if (event.pointerType === "touch" || event.button !== 0) return;
    drag.current = { kind, value, x: event.clientX, y: event.clientY, ghost: null, over: null };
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
      ghost.textContent =
        current.kind === "file" ? FILES[current.value as FileKey].name : current.value;
      layer.appendChild(ghost);
      current.ghost = ghost;
      desk.dataset.dragging = current.kind;
    }
    const base = desk.getBoundingClientRect();
    current.ghost.style.transform = `translate(${String(event.clientX - base.left + 8)}px, ${String(event.clientY - base.top + 8)}px)`;
    const under = document.elementFromPoint(event.clientX, event.clientY);
    const over = under?.closest(current.kind === "file" ? "[data-file-drop]" : "[data-target]");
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
    if (!commit || !current.over) return;
    if (current.kind === "file") {
      visitor({ type: "file", file: current.value as FileKey }, false);
      return;
    }
    const target = current.over.getAttribute("data-target") as Target | null;
    if (target) visitor({ type: "place", column: current.value, target }, false);
  };

  /** The click that ends a drag is not a pick. */
  const afterDrag = () => {
    if (!dragged.current) return false;
    dragged.current = false;
    return true;
  };

  const onChip = (column: Column) => {
    if (afterDrag()) return;
    visitor({ type: "pick", column: state.picked === column ? null : column });
  };

  const onFile = (next: FileKey) => {
    if (afterDrag()) return;
    visitor({ type: "file", file: next });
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
  const idFinding = state.recordId ? recordIdFinding(state.recordId, state.file) : null;
  const kept = keptColumns(state);
  const grain = grainWarning(state);
  const other = FILES[otherFile(state.file)];
  const asking = state.ai === "asking";

  return (
    <div
      ref={root}
      className="map-desk"
      data-testid="mapping-desk"
      data-file={state.file}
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

      <div className="map-board" data-file-drop>
        <section className="map-file" aria-labelledby="map-file-title">
          <h3 id="map-file-title" className="map-panel-title">
            {file.name}
            <span>
              {file.via} · {plural(file.columns.length, "column")} ·{" "}
              {plural(file.rows.length, "row")}
            </span>
          </h3>
          <ul className="map-columns" aria-label={`Columns in ${file.name}`}>
            {file.columns.map((column) => {
              const feeds = attributeOf(state, column);
              const names = column === state.recordId;
              const where = [feeds && attributeLabel(feeds), names && "Record id"]
                .filter(Boolean)
                .join(" · ");
              return (
                <li key={`${file.key}:${column}`}>
                  <button
                    type="button"
                    className="map-chip"
                    data-column={column}
                    data-mapped={Boolean(where)}
                    aria-pressed={state.picked === column}
                    aria-label={`${column}${where ? `, goes to ${where}` : ", not mapped"}`}
                    onPointerDown={(event) => {
                      onPointerDown(event, "column", column);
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
              data-ai={state.recordIdReason !== null}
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
                    ? state.recordIdReason
                      ? `From the statistics: ${state.recordIdReason}`
                      : `${idFinding ? "Caught. " : ""}${recordIdLine(state.recordId, state.file)}`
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

      {/* The grain check, and the other file to drop. One button, whose words
          change with the file on the desk, so the keyboard stays where it was. */}
      <section
        className="map-grain"
        aria-labelledby="map-grain-title"
        data-testid="mapping-grain"
        data-warned={grain !== null}
      >
        <h3 id="map-grain-title" className="map-panel-title">
          Grain check
          <span>Is each row one {DATASET.noun}?</span>
        </h3>
        <div className="map-grain-verdict">
          {grain ? (
            <p className="map-grain-flag" data-testid="mapping-grain-warning">
              <CircleAlert className="map-grain-glyph" aria-hidden="true" />
              <span>
                <strong>Warning, not a block.</strong> <Message text={grain.message} />
              </span>
            </p>
          ) : (
            <div className="map-grain-clear">
              <p>
                <strong>{file.name}: no warning.</strong>
              </p>
              <ul>
                {grainChecks(state).map((line) => (
                  <li key={line}>
                    <Message text={line} />
                  </li>
                ))}
              </ul>
              <p className="map-grain-why">
                Why it checks: a contacts export here runs without an error, and merges colleagues
                into their company.
              </p>
            </div>
          )}
        </div>
        <button
          type="button"
          className="map-file-card"
          data-file={other.key}
          data-testid="mapping-other-file"
          onPointerDown={(event) => {
            onPointerDown(event, "file", other.key);
          }}
          onPointerMove={onPointerMove}
          onPointerUp={() => {
            endDrag(true);
          }}
          onPointerCancel={() => {
            endDrag(false);
          }}
          onClick={() => {
            onFile(other.key);
          }}
        >
          <FileText aria-hidden="true" className="map-file-card-glyph" />
          <span className="map-file-card-name">{other.name}</span>
          <span className="map-file-card-hint">
            {other.people ? `Drop it on ${DATASET.name}` : "Use it instead"}
          </span>
        </button>
      </section>

      <div className="map-controls">
        <div className="map-actions">
          <Button onClick={ask} disabled={!canAsk(state) || playing} data-testid="mapping-ask-ai">
            <Sparkles aria-hidden="true" />
            {asking ? "Analysing…" : "Analyse with AI"}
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
          The record id and the grain check come from the file&apos;s statistics, with or without
          AI. The model is sent column names, fill rates and value shapes ({shapesOf("Web")[0]},{" "}
          {shapesOf("Ph#")[0]}), never a value, and only when AI is on for your organisation: on its
          own AI key, or on ours once we switch it on.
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
              {file.name} into {DATASET.name}
              {file.rows.length > SHOWN_ROWS &&
                ` · the first ${String(SHOWN_ROWS)} of ${String(file.rows.length)} rows`}
            </span>
          </h3>
          <p className="map-count" aria-hidden="true">
            <strong>{shown}</strong>
            <span>{state.folded && shown === groups ? "accounts" : "rows"}</span>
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
              "--rows": SHOWN_ROWS,
              "--groups": new Set(rows.map((row) => row.entity)).size,
            } as CSSProperties
          }
        >
          <ol className="map-rows" aria-label={`Rows in ${file.name}`} key={file.key}>
            {rows.map((row, index) => {
              const { group, member } = foldSlot(index, state.file);
              const account = accounts.find((candidate) => candidate.entity === row.entity);
              const view = file.view(row);
              return (
                <li
                  key={view.id}
                  className="map-row"
                  data-lead={member === 0}
                  style={{ "--row": index, "--group": group, "--member": member } as CSSProperties}
                >
                  <span className="map-row-id">{view.id}</span>
                  <span className="map-row-name">{view.name}</span>
                  <span className="map-row-city">{view.aside}</span>
                  {member === 0 && account && (
                    <span className="map-row-account" data-testid="mapping-account">
                      {account.entity} ·{" "}
                      {plural(
                        account.rows.length,
                        file.people ? "person" : "row",
                        file.people ? "people" : "rows",
                      )}
                    </span>
                  )}
                </li>
              );
            })}
          </ol>
          {/* Hidden (visibility, so out of the tab order and the tree) until
              the rows have folded and left its space empty. */}
          <div className="map-payoff" data-testid="mapping-payoff">
            {file.people ? (
              <p>
                <strong>
                  {plural(file.rows.length, "person", "people")} →{" "}
                  {plural(accounts.length, "account")}.
                </strong>{" "}
                Each person merged into the company they work at: what the grain check warned about.
                An accounts export, or a person dataset, keeps them apart.
              </p>
            ) : (
              <p>
                <strong>
                  {plural(file.rows.length, "row")} → {plural(accounts.length, "account")}.
                </strong>{" "}
                {kept.length > 0 &&
                  `${kept.join(" and ")} ${kept.length === 1 ? "is" : "are"} not mapped: kept with each record, not dropped.`}
              </p>
            )}
            <a className="story-text-link" href="#scored">
              How each pair is decided
            </a>
          </div>
        </div>
      </section>
    </div>
  );
}
