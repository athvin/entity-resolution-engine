"use client";

import { useEffect, useRef, useState, type CSSProperties, type PointerEvent } from "react";
import { GripVertical, Minus } from "lucide-react";

import {
  CONNECTIONS,
  DATASETS,
  POSTER,
  bindingId,
  datasetsUsing,
  has,
  setups,
  supports,
  toggle,
  type Binding,
  type ConnectionKey,
  type DatasetKey,
  type Side,
} from "./connections-model";
import "./connections-board.css";

const SIDE_WORD: Record<Side, string> = { in: "In", out: "Out" };

interface Drag {
  connection: ConnectionKey;
  x: number;
  y: number;
}

/** The dock under a viewport point, from its `data-dock` attribute. */
function dockAt(x: number, y: number): { dataset: DatasetKey; side: Side } | null {
  const element = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-dock]");
  const [dataset, side] = (element?.dataset.dock ?? "").split(":");
  if ((dataset === "customers" || dataset === "accounts") && (side === "in" || side === "out")) {
    return { dataset, side };
  }
  return null;
}

/**
 * The connections board on /integrations (#1631): "Connect once. Use it
 * anywhere." A shelf of connections above two datasets, Customers and
 * Accounts, each with an in side and an out side. Drag a connection onto a
 * side and a binding takes its place there, with the cadence or trigger it
 * runs on; the same Salesforce card can feed both datasets and take one's
 * golden records back.
 *
 * Dragging is the shortcut, never the only way: every card carries a
 * pressable In and Out per dataset, which is what a keyboard, a screen reader
 * and a touch screen without precise dragging use. The grip that starts a drag
 * is a pointer affordance only (`aria-hidden`, out of the tab order).
 *
 * Every binding has a fixed slot in its dock from the server render on, so a
 * binding arriving or leaving is a fade inside a slot that never changes size,
 * and hydration swaps nothing in the page's flow. The first render is the
 * poster: six bindings, Salesforce on both datasets.
 */
export function ConnectionsBoard() {
  const [bindings, setBindings] = useState<readonly Binding[]>(POSTER);
  const [ready, setReady] = useState(false);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [over, setOver] = useState<string | null>(null);
  /** The connection a reader is pointing at or focused on: its bindings light up. */
  const [focus, setFocus] = useState<ConnectionKey | null>(null);
  const [said, setSaid] = useState("");
  const dragging = useRef<ConnectionKey | null>(null);

  useEffect(() => {
    setReady(true);
  }, []);

  const label = (key: ConnectionKey) => CONNECTIONS.find((spec) => spec.key === key)?.label ?? key;
  const datasetLabel = (key: DatasetKey) => DATASETS.find((d) => d.key === key)?.label ?? key;

  function flip(binding: Binding) {
    if (!supports(binding.connection, binding.side)) {
      setSaid(
        `${label(binding.connection)} cannot ${binding.side === "in" ? "bring records in" : "take records out"}.`,
      );
      return;
    }
    const on = !has(bindings, binding);
    // A functional update: two quick presses never apply to a stale copy.
    setBindings((current) => toggle(current, binding));
    setSaid(
      `${label(binding.connection)} ${on ? "attached to" : "removed from"} ${datasetLabel(binding.dataset)}, ${binding.side}.`,
    );
  }

  function startDrag(event: PointerEvent<HTMLElement>, connection: ConnectionKey) {
    if (event.button !== 0) return;
    event.preventDefault();
    dragging.current = connection;
    event.currentTarget.setPointerCapture(event.pointerId);
    setDrag({ connection, x: event.clientX, y: event.clientY });
  }

  function moveDrag(event: PointerEvent<HTMLElement>) {
    const connection = dragging.current;
    if (!connection) return;
    setDrag({ connection, x: event.clientX, y: event.clientY });
    const dock = dockAt(event.clientX, event.clientY);
    setOver(dock ? `${dock.dataset}:${dock.side}` : null);
  }

  function endDrag(event: PointerEvent<HTMLElement>) {
    const connection = dragging.current;
    dragging.current = null;
    setDrag(null);
    setOver(null);
    if (!connection) return;
    const dock = dockAt(event.clientX, event.clientY);
    if (!dock) return;
    const binding = { connection, ...dock };
    if (has(bindings, binding)) return;
    flip(binding);
  }

  const used = setups(bindings);

  const renderDock = (dataset: (typeof DATASETS)[number], side: Side) => {
    const dock = `${dataset.key}:${side}`;
    const accepts = drag ? supports(drag.connection, side) : false;
    const slots = CONNECTIONS.filter((spec) => spec.sides[side] !== undefined);
    const filled = slots.filter((spec) =>
      has(bindings, { connection: spec.key, dataset: dataset.key, side }),
    ).length;
    return (
      <div
        key={side}
        className="conn-dock"
        data-dock={dock}
        data-side={side}
        data-filled={filled > 0 ? "" : undefined}
        data-accepts={drag ? accepts : undefined}
        data-over={over === dock && accepts ? "" : undefined}
        data-testid={`dock-${dataset.key}-${side}`}
      >
        <p className="conn-dock-title">
          {side === "in" ? "In" : "Out"}
          <span>{filled === 0 ? "nothing yet" : String(filled)}</span>
        </p>
        <ul className="conn-slots">
          {slots.map((spec) => {
            const binding = { connection: spec.key, dataset: dataset.key, side };
            const on = has(bindings, binding);
            return (
              <li
                key={spec.key}
                className="conn-binding"
                data-on={on}
                data-connection={spec.key}
                data-testid={`binding-${bindingId(binding)}`}
                inert={!on}
                aria-hidden={!on}
              >
                <span className="conn-binding-name">{spec.label}</span>
                <span className="conn-chip">{spec.sides[side]}</span>
                <button
                  type="button"
                  className="conn-remove"
                  aria-label={`Remove ${spec.label} from ${dataset.label}, ${side}`}
                  disabled={!ready}
                  onClick={() => {
                    flip(binding);
                    // The binding goes inert; focus goes to the card's own
                    // toggle for it, the control that brings it back.
                    document.getElementById(`attach-${bindingId(binding)}`)?.focus();
                  }}
                >
                  <Minus aria-hidden="true" />
                </button>
                <span className="conn-line" aria-hidden="true" />
              </li>
            );
          })}
        </ul>
      </div>
    );
  };

  return (
    <div
      className="conn"
      data-testid="connections-board"
      data-ready={ready ? "" : undefined}
      data-dragging={drag ? drag.connection : undefined}
      data-focus={focus ?? undefined}
    >
      <ul className="conn-shelf" aria-label="Connections">
        {CONNECTIONS.map((spec) => {
          const datasets = datasetsUsing(bindings, spec.key);
          return (
            <li
              key={spec.key}
              className="conn-card"
              data-connection={spec.key}
              data-testid={`connection-${spec.key}`}
              onPointerEnter={() => {
                setFocus(spec.key);
              }}
              onPointerLeave={() => {
                setFocus(null);
              }}
              onFocus={() => {
                setFocus(spec.key);
              }}
              onBlur={() => {
                setFocus(null);
              }}
            >
              <div className="conn-card-head">
                <span
                  className="conn-grip"
                  aria-hidden="true"
                  onPointerDown={(event) => {
                    startDrag(event, spec.key);
                  }}
                  onPointerMove={moveDrag}
                  onPointerUp={endDrag}
                  onPointerCancel={endDrag}
                >
                  <GripVertical />
                </span>
                <p className="conn-card-name">
                  <strong>{spec.label}</strong>
                  <span>{spec.how}</span>
                </p>
              </div>
              <p className="conn-card-scope">
                {spec.scope === "org" ? "One connection for every dataset" : "Set up per dataset"}
                <span data-testid={`connection-${spec.key}-used`}>
                  {datasets === 0
                    ? "not in use"
                    : `used by ${String(datasets)} of ${String(DATASETS.length)}`}
                </span>
              </p>
              <div className="conn-attach">
                {DATASETS.map((dataset) => (
                  <div
                    key={dataset.key}
                    className="conn-attach-row"
                    role="group"
                    aria-label={dataset.label}
                  >
                    <span className="conn-attach-name" aria-hidden="true">
                      {dataset.label}
                    </span>
                    {(["in", "out"] as const).map((side) => {
                      const binding = { connection: spec.key, dataset: dataset.key, side };
                      const can = supports(spec.key, side);
                      return (
                        <button
                          key={side}
                          type="button"
                          className="conn-toggle"
                          aria-pressed={can ? has(bindings, binding) : undefined}
                          aria-label={`${SIDE_WORD[side]} — ${spec.label} ${side === "in" ? "into" : "out of"} ${dataset.label}`}
                          disabled={!ready || !can}
                          id={`attach-${bindingId(binding)}`}
                          data-testid={`attach-${bindingId(binding)}`}
                          onClick={() => {
                            flip(binding);
                          }}
                        >
                          {SIDE_WORD[side]}
                        </button>
                      );
                    })}
                  </div>
                ))}
              </div>
              <a className="conn-docs" href={spec.docs}>
                {spec.label} docs
              </a>
            </li>
          );
        })}
      </ul>

      <div className="conn-stage">
        {DATASETS.map((dataset) => (
          <section
            key={dataset.key}
            className="conn-dataset"
            aria-label={`${dataset.label} dataset`}
            data-testid={`dataset-${dataset.key}`}
          >
            {renderDock(dataset, "in")}
            <div className="conn-core">
              <p className="conn-core-eyebrow">Dataset</p>
              <p className="conn-core-name">{dataset.label}</p>
              <p className="conn-core-grain">{dataset.grain}</p>
            </div>
            {renderDock(dataset, "out")}
          </section>
        ))}
      </div>

      <p className="conn-summary" data-testid="connections-summary">
        {bindings.length} {bindings.length === 1 ? "binding" : "bindings"} from {used}{" "}
        {used === 1 ? "connection" : "connections"} set up.
      </p>
      <p className="sr-only" role="status">
        {said}
      </p>

      {drag && (
        <span
          className="conn-ghost"
          aria-hidden="true"
          style={{ "--x": `${String(drag.x)}px`, "--y": `${String(drag.y)}px` } as CSSProperties}
        >
          {label(drag.connection)}
        </span>
      )}
    </div>
  );
}
