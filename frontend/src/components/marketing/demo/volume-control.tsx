"use client";

import type { CSSProperties } from "react";
import { formatCompactRecords } from "@/lib/pricing/calculator";
import { PRICING_CONFIG } from "@/lib/pricing/config";
import { volumeAtPosition, volumeLabel } from "./story-model";

export function VolumeControl({
  id,
  position,
  onChange,
  disabled,
  className = "",
}: {
  id: string;
  position: number;
  onChange: (position: number) => void;
  disabled?: boolean;
  className?: string;
}) {
  const volume = volumeLabel(volumeAtPosition(position));
  return (
    <div className={`story-volume-control ${className}`}>
      <label htmlFor={id}>
        Records across your sources <output htmlFor={id}>{volume}</output>
      </label>
      <input
        id={id}
        type="range"
        min="0"
        max="100"
        step="any"
        value={position}
        disabled={disabled}
        style={{ "--range-fill": `${String(position)}%` } as CSSProperties}
        aria-valuetext={`${volume} records across your sources`}
        onChange={(event) => {
          onChange(Number(event.target.value));
        }}
      />
      <div className="story-range-labels">
        <span>{formatCompactRecords(PRICING_CONFIG.SLIDER_MIN_RECORDS)}</span>
        <span>{formatCompactRecords(PRICING_CONFIG.SLIDER_MAX_RECORDS)}</span>
      </div>
    </div>
  );
}
