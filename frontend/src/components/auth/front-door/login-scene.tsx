import type { CSSProperties } from "react";

import { GoldenCard, RecordCard } from "@/components/marketing/scene/marks";
import {
  MERIDIAN_ENTITY,
  MERIDIAN_GOLDEN,
  MERIDIAN_NAME,
  MERIDIAN_SOURCES,
  type MeridianSourceKey,
} from "@/components/marketing/scene/meridian";
import { ScenePlayback } from "@/components/marketing/scene/scene-playback";

import { FrontDoorEyebrow, FrontDoorHeadline } from "./front-door-frame";
import "./login-scene.css";

/**
 * Where each record starts (scattered across the stage) and where it rests
 * (stacked behind the golden record, its source label showing). Container
 * units, so the scatter scales with the stage; the phone band scales it down
 * again with `--spread`.
 */
const PATHS = [
  { x0: "-30cqw", y0: "-26cqh", r0: "-8deg", y1: "-24cqh", stack: "-3", s: "0.9" },
  { x0: "26cqw", y0: "-4cqh", r0: "6deg", y1: "0cqh", stack: "-2", s: "0.94" },
  { x0: "-16cqw", y0: "28cqh", r0: "-4deg", y1: "24cqh", stack: "-1", s: "0.98" },
] as const;

const SOURCE_LABEL: Record<MeridianSourceKey, string> = {
  salesforce: "Salesforce",
  csv: "CSV upload",
  api: "API",
};

/** The golden record's two values, each from a different source, each named. */
const PAYOFF = MERIDIAN_GOLDEN.filter(
  (value) => value.field === "Domain" || value.field === "Address",
);

/**
 * The login poster (#1403): Meridian Supply's three scattered records drift
 * together and settle into one golden record, then hold. It is the home
 * hero's story told once more at the door, in the same marks, so signing in
 * reads as the next scene of dupezero.com rather than a different product.
 *
 * Pure CSS on a server component, played once with Replay (`ScenePlayback`).
 * Its normal styles are the settled picture, which is what reduced motion,
 * the axe sweep and the visual baseline see. The stage is `aria-hidden`; the
 * caption says the same in words.
 */
export function LoginScene({ eyebrow }: { eyebrow: string }) {
  return (
    <>
      <FrontDoorEyebrow>{eyebrow}</FrontDoorEyebrow>
      <FrontDoorHeadline lines={["Your sources.", "Your rules.", "Records you can trust."]} />
      <figure className="login-scene" data-testid="login-scene">
        <div className="login-scene-stage" id="login-scene-stage" aria-hidden="true">
          {MERIDIAN_SOURCES.map((source, index) => {
            const path = PATHS[index] ?? PATHS[0];
            return (
              <RecordCard
                key={source.key}
                className="login-scene-record"
                data-index={index}
                style={
                  {
                    "--x0": path.x0,
                    "--y0": path.y0,
                    "--r0": path.r0,
                    "--y1": path.y1,
                    "--stack": path.stack,
                    "--s2": path.s,
                  } as CSSProperties
                }
                source={source.label}
                title={source.raw.name}
                fields={[{ label: "Domain", value: source.raw.domain }]}
              />
            );
          })}
          <GoldenCard
            className="login-scene-golden"
            entity={MERIDIAN_ENTITY}
            title={MERIDIAN_NAME}
            fields={PAYOFF.map((value) => ({
              field: value.field,
              value: value.value,
              provenance: `from ${SOURCE_LABEL[value.from]}`,
            }))}
          />
        </div>
        <figcaption className="front-door-caption">
          <span>Three versions of Meridian Supply become one golden record you can trust.</span>
          <ScenePlayback target="login-scene-stage" label="Replay the sign-in scene" />
        </figcaption>
      </figure>
    </>
  );
}
