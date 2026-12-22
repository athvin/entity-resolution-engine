"use client";

import Link from "next/link";
import { useRef, useState } from "react";
import { VolumeControl } from "./demo/volume-control";
import { TrailBridges } from "./demo/trail-bridges";
import { StoryFlow } from "./demo/story-flow";
import { UsageStream } from "./demo/usage-stream";
import { AuditStory } from "./demo/audit-story";
import { PriceCrescendo } from "./demo/price-crescendo";
import {
  DEMO_DATASETS,
  SOURCE_NAMES,
  DEFAULT_VOLUME_POSITION,
  packetCount,
  volumeAtPosition,
  volumeLabel,
} from "./demo/story-model";

export function InteractiveStory() {
  const story = useRef<HTMLDivElement>(null);
  const [dataset, setDataset] = useState(0);
  const [assignments, setAssignments] = useState<number[][]>(
    DEMO_DATASETS.map((d) => [...d.sources]),
  );
  const [volumePosition, setVolumePosition] = useState(DEFAULT_VOLUME_POSITION);
  const [paused, setPaused] = useState(false);
  const [auditing, setAuditing] = useState(false);
  const sources = assignments[dataset] ?? [];
  const active = DEMO_DATASETS[dataset] ?? DEMO_DATASETS[0];
  const volume = volumeAtPosition(volumePosition);
  const count = packetCount(volumePosition);
  return (
    <div ref={story} className="continuous-story">
      <TrailBridges
        story={story}
        revision={`${String(dataset)}-${sources.join(",")}`}
        paused={paused}
        count={sources.length ? count : 0}
        sources={sources.flatMap((i) => {
          const name = SOURCE_NAMES[i];
          return name ? [name] : [];
        })}
      />
      <StoryFlow
        dataset={dataset}
        sources={sources}
        volumePosition={volumePosition}
        locked={auditing}
        paused={paused}
        onPause={setPaused}
        onDataset={setDataset}
        onVolume={setVolumePosition}
        onSource={(i) => {
          setAssignments((all) =>
            all.map((set, index) =>
              index !== dataset
                ? set
                : set.includes(i)
                  ? set.filter((s) => s !== i)
                  : [...set, i].sort((a, b) => a - b),
            ),
          );
        }}
      />
      <AuditStory onRunning={setAuditing} />
      <section id="usage" className="story-section story-usage" data-testid="marketing-usage">
        <div className="story-section-heading">
          <p className="story-eyebrow">07 / What it costs</p>
          <h2>
            Your records set the price.
            <br />
            <span className="story-muted">Nothing else does.</span>
          </h2>
          <p>
            Set the records across your sources. The estimate is the pricing page&rsquo;s own for
            the same count.
          </p>
        </div>
        <div className="story-usage-summary">
          <div>
            <strong>{volumeLabel(volume)}</strong>
            <span>records across your sources</span>
          </div>
          <div>
            <strong>{sources.length}</strong>
            <span>selected sources</span>
          </div>
          <div>
            <strong>{active.name}</strong>
            <span>within your organization</span>
          </div>
        </div>
        {/* One control, the one that moves the price. Sources and dataset are
            chosen once, in the flow above: neither changes what this costs. */}
        <fieldset className="story-controls" disabled={auditing}>
          <legend className="sr-only">Adjust the usage example</legend>
          <VolumeControl id="usage-volume" position={volumePosition} onChange={setVolumePosition} />
          <p>
            Sources and dataset follow your choices in{" "}
            <a href="#flow" className="story-text-link">
              the flow above
            </a>
            . Neither changes the price.
          </p>
          <p role="status" style={{ visibility: auditing ? "visible" : "hidden" }}>
            Configuration is held while the audit plays.
          </p>
        </fieldset>
        <UsageStream
          sourceCount={sources.length}
          dataset={active.name}
          volume={volume}
          volumePosition={volumePosition}
        />
        <PriceCrescendo records={volume} sources={sources.length} />
        <div className="story-pricing-note">
          <h3>Pricing follows your records.</h3>
          <p>
            Pricing is based on the total records you connect, added together across every system,
            never on the number of systems, connectors or users. The estimate is the yearly price
            without the support add-on; the pricing page has every term.
          </p>
          <p>Animation density is illustrative, not a throughput or capacity benchmark.</p>
          <Link href="/docs#usage" className="story-text-link">
            Read how usage is measured →
          </Link>
        </div>
      </section>
    </div>
  );
}
