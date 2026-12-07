"use client";

import { Check } from "lucide-react";

import { RecordCard } from "@/components/marketing/scene/marks";
import { landedPhases, type Beat, type EntityKind, type Phase } from "@/lib/domain/welcome-beats";
import { useObservedChange } from "@/lib/use-motion";
import { cn } from "@/lib/utils";

import { FrontDoorEyebrow, FrontDoorHeadline } from "./front-door-frame";
import "./welcome.css";

/** What each provisioning phase puts on the ground, in the order they land. */
const PIECES: readonly { phase: Phase; label: string; detail: (scene: SceneFacts) => string }[] = [
  { phase: "registered", label: "Registry", detail: (s) => `dupezero.com/${s.slug}` },
  { phase: "provisioning", label: "Storage", detail: () => "its own lake" },
  {
    phase: "config_ready",
    label: "Configuration",
    detail: (s) => `v1 · ${s.kind === "account" ? "accounts" : "people"}`,
  },
  { phase: "dataset_ready", label: "Dataset", detail: () => "default" },
  { phase: "keys_ready", label: "Access keys", detail: () => "viewer · steward · admin" },
  { phase: "active", label: "Workspace", detail: () => "active" },
];

interface SceneFacts {
  readonly slug: string;
  readonly kind: EntityKind;
}

/** The record a founder's workspace will hold, drawn in the site's marks. */
export function KindMark({ kind, className }: { kind: EntityKind; className?: string }) {
  return kind === "account" ? (
    <RecordCard
      className={cn("welcome-kind-mark", className)}
      source="Account"
      title="Meridian Supply"
      fields={[{ label: "Domain", value: "meridiansupply.example" }]}
    />
  ) : (
    <RecordCard
      className={cn("welcome-kind-mark", className)}
      source="Person"
      title="Dana Whitfield"
      fields={[{ label: "Email", value: "dana@whitfield.example" }]}
    />
  );
}

function Piece({
  label,
  detail,
  landed,
  phase,
}: {
  label: string;
  detail: string;
  landed: boolean;
  phase: Phase;
}) {
  // Moves only when it is SEEN to land (motion.md's rule): a piece that was
  // already landed when the stage mounted is drawn at rest. Each piece keeps
  // its own clock, so a phase that arrives early lands at once beside the one
  // still landing — nothing waits in a queue.
  const seen = useObservedChange(landed);
  return (
    <li
      key={seen}
      className={cn("welcome-piece", landed && seen > 0 && "welcome-piece-arrived")}
      data-phase={phase}
      data-landed={landed}
      data-testid={`welcome-piece-${phase}`}
    >
      <span className="welcome-piece-glyph">{landed ? <Check /> : null}</span>
      <span className="welcome-piece-label">{label}</span>
      <span className="welcome-piece-detail">{landed ? detail : "\u00a0"}</span>
    </li>
  );
}

const EYEBROW: Record<Beat, string> = {
  identity: "A new workspace",
  name: "A new workspace",
  kind: "A new workspace",
  provisioning: "Setting up · live",
  ready: "Ready",
};

const CAPTION: Record<Beat, string> = {
  identity: "Empty ground: nothing exists until you name it.",
  name: "The name becomes your workspace's address.",
  kind: "Choose what it resolves; the matching model follows.",
  provisioning: "Each piece lands when the server reports it, never before.",
  ready: "Every piece is in place.",
};

/**
 * /welcome's scene (#1403): build something new. Empty ground, then the
 * workspace's name, the kind of record it will hold, and the six pieces
 * provisioning puts in place — each landing only when the status endpoint
 * has reported its phase, because the reducer holds no phase it was not told.
 *
 * Decorative (`aria-hidden`); the card beside it says the same in words, and
 * the phase list there is the live region.
 */
export function WelcomeStage({
  beat,
  name,
  slug,
  kind,
  phase,
}: {
  beat: Beat;
  name: string;
  slug: string;
  kind: EntityKind;
  phase: Phase | null;
}) {
  const landed = new Set(landedPhases({ phase }));
  const facts: SceneFacts = { slug: slug || "…", kind };
  const shown = beat === "kind" || beat === "provisioning" || beat === "ready";
  return (
    <>
      <FrontDoorEyebrow>{EYEBROW[beat]}</FrontDoorEyebrow>
      <FrontDoorHeadline lines={["Build something new.", "Your workspace, piece by piece."]} />
      <figure className="welcome-scene" data-beat={beat} data-testid="welcome-scene">
        <div className="welcome-plot" aria-hidden="true" data-ready={beat === "ready"}>
          <div className="welcome-plot-head">
            <span className="welcome-plot-name" data-testid="welcome-plot-name">
              {name.trim() || "Your workspace"}
            </span>
            <span className="welcome-plot-slug">dupezero.com/{facts.slug}</span>
          </div>
          <div className="welcome-plot-kind" data-shown={shown}>
            <KindMark kind={kind} />
            <span className="welcome-plot-kind-slot">Records · chosen next</span>
          </div>
          <ol className="welcome-pieces">
            {PIECES.map((piece) => (
              <Piece
                key={piece.phase}
                phase={piece.phase}
                label={piece.label}
                detail={piece.detail(facts)}
                landed={landed.has(piece.phase)}
              />
            ))}
          </ol>
        </div>
        <figcaption className="front-door-caption">
          <span>{CAPTION[beat]}</span>
        </figcaption>
      </figure>
    </>
  );
}
