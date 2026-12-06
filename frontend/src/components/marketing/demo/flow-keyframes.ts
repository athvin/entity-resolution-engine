/** One sampled position of a sprite along its path. */
export type FlowSample = { offset: number; x: number; y: number; opacity: number };

/** Largest drift a dropped sample may introduce: half a CSS pixel, 1% opacity. */
const MAX_PX = 0.5;
const MAX_OPACITY = 0.01;

/**
 * Drop every sample that linear interpolation between its neighbours already
 * reproduces, so a sprite's keyframes describe the path's corners rather than
 * every 4px of it.
 *
 * The motion is `easing: "linear"` and offsets are proportional to distance, so
 * on a straight run the browser interpolates the dropped positions exactly; only
 * bends and the opacity ramps need intermediate keyframes. This is
 * Ramer–Douglas–Peucker over (time, x, y, opacity), with interpolation by
 * offset rather than by nearest point, because the sprite must still be in the
 * same place at the same time.
 *
 * Why it matters: the trails sampled up to 600 keyframes per sprite and the
 * home page runs dozens of sprites. WebKit re-resolves those effects on every
 * scroll frame, paused or not, and a 700ms scroll there rendered in 3–5 frames
 * of ~300ms each. With the corners alone it holds 60fps.
 */
export function simplifySamples(samples: readonly FlowSample[]): FlowSample[] {
  if (samples.length <= 2) return [...samples];
  const keep = new Uint8Array(samples.length);
  keep[0] = 1;
  keep[samples.length - 1] = 1;
  const stack: [number, number][] = [[0, samples.length - 1]];
  for (let range = stack.pop(); range; range = stack.pop()) {
    const [from, to] = range;
    const a = samples[from];
    const b = samples[to];
    if (!a || !b || to - from < 2) continue;
    const span = b.offset - a.offset;
    let worst = 0;
    let split = -1;
    for (let index = from + 1; index < to; index++) {
      const s = samples[index];
      if (!s) continue;
      const u = span > 0 ? (s.offset - a.offset) / span : 0;
      const dx = a.x + (b.x - a.x) * u - s.x;
      const dy = a.y + (b.y - a.y) * u - s.y;
      const dOpacity = Math.abs(a.opacity + (b.opacity - a.opacity) * u - s.opacity);
      const error = Math.max(Math.hypot(dx, dy) / MAX_PX, dOpacity / MAX_OPACITY);
      if (error > worst) {
        worst = error;
        split = index;
      }
    }
    if (worst > 1 && split > 0) {
      keep[split] = 1;
      stack.push([from, split], [split, to]);
    }
  }
  return samples.filter((_, index) => keep[index] === 1);
}

/** Where each record on a looping path starts in its cycle, in milliseconds.
 * Even spacing made every source release a record at the same instant, so
 * each path gets its own phase and each record a jitter inside its slot.
 * Seeded by the path's clock key rather than `Math.random`: a record and its
 * transmitted light share that key, so they keep one clock, and a rebuild
 * (resize, a source toggled) does not reshuffle the stream. */
export function sporadicOffsets(key: string, count: number, duration: number): number[] {
  let seed = 2166136261;
  for (let i = 0; i < key.length; i++) seed = Math.imul(seed ^ key.charCodeAt(i), 16777619);
  const random = () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t ^= t + Math.imul(t ^ (t >>> 7), 61 | t);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const slot = duration / Math.max(1, count);
  const phase = random() * duration;
  // Up to 70% of a slot either way, so neighbours bunch and spread but the
  // order on the path holds and two records never coincide.
  return Array.from(
    { length: count },
    (_, batch) =>
      (((phase + slot * batch + (random() - 0.5) * 0.7 * slot) % duration) + duration) % duration,
  );
}

/** How long one loop of a path takes, as a multiple of its nominal duration.
 * Every path ran the same loop, so every source kept one shared rhythm; each
 * now runs between 0.75x and 1.35x, so no two sources stay in step. Seeded by
 * the same clock key as `sporadicOffsets`, so a record and its transmitted
 * light still share a period. */
export function cadence(key: string): number {
  let seed = 2166136261 ^ 0x9e3779b9;
  for (let i = 0; i < key.length; i++) seed = Math.imul(seed ^ key.charCodeAt(i), 16777619);
  // murmur3's fmix32: keys that differ by one character (two wires a few
  // pixels apart) must still land far apart.
  seed ^= seed >>> 16;
  seed = Math.imul(seed, 0x85ebca6b);
  seed ^= seed >>> 13;
  seed = Math.imul(seed, 0xc2b2ae35);
  seed ^= seed >>> 16;
  return 0.75 + 0.6 * ((seed >>> 0) / 4294967296);
}
