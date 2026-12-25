"use client";

import { useEffect, useRef } from "react";

import {
  buildFilm,
  clamp01,
  faceAt,
  isFolded,
  LAST_BEAT,
  moveProgress,
  OPENING_SHIFT,
  playhead,
  ramp,
  SOURCE_ANCHORS,
  standingRecords,
  type Card,
} from "./film-model";
import { FILM_SOURCES, LEAD } from "./film-people";

type Point = { x: number; y: number };
type Drawn = Point & {
  card: Card;
  depth: number;
  /** Pixels per card unit. */
  scale: number;
  /** The card's own right, up and outward directions, in view space. */
  right: number[];
  up: number[];
  out: number[];
  light: number;
};

const SHADES = 64;
/** A card, in its own drawing units; 100 of them are one stage unit. */
const CARD = { width: 340, height: 190, radius: 16, edge: 9 } as const;
/** The avatar's centre from the card's, where a thread takes hold. It and the name
 * sit in the top strip, the part a fanned deck leaves in sight. */
const AVATAR = { x: 32 - CARD.width / 2, y: 23 - CARD.height / 2, radius: 16 } as const;
/** Towards the light, in view space: above, left, and in front. */
const LIGHT = [-0.36, 0.42, 0.83] as const;
/** The camera's distance, in stage units: gentle, so cards read as cards. */
const CAMERA = 34;
const INTRO_MS = 1800;
const mix = (a: number, b: number, t: number) => a + (b - a) * t;

/** A colour token as numbers, whatever colour space it is written in. */
function rgb(context: CanvasRenderingContext2D, color: string): [number, number, number] {
  context.clearRect(0, 0, 1, 1);
  context.fillStyle = color;
  context.fillRect(0, 0, 1, 1);
  const [r = 0, g = 0, b = 0] = context.getImageData(0, 0, 1, 1).data;
  context.clearRect(0, 0, 1, 1);
  return [r, g, b];
}

/** Rows of Rx(x)·Ry(y)·Rz(z), flattened. */
function rotation(x: number, y: number, z: number): number[] {
  const [sx, cx, sy, cy] = [Math.sin(x), Math.cos(x), Math.sin(y), Math.cos(y)];
  const [sz, cz] = [Math.sin(z), Math.cos(z)];
  return [
    cy * cz,
    -cy * sz,
    sy,
    cx * sz + sx * sy * cz,
    cx * cz - sx * sy * sz,
    -sx * cy,
    sx * sz - cx * sy * cz,
    sx * cz + cx * sy * sz,
    cx * cy,
  ];
}
function apply(m: readonly number[], x: number, y: number, z: number): number[] {
  const at = (i: number) => m[i] ?? 0;
  return [
    at(0) * x + at(1) * y + at(2) * z,
    at(3) * x + at(4) * y + at(5) * z,
    at(6) * x + at(7) * y + at(8) * z,
  ];
}

const clip = (value: string, length: number) =>
  value.length > length ? `${value.slice(0, length - 1)}…` : value;

/**
 * Draws the record film. The reader's scroll is the playhead; time only
 * smooths it, so nothing moves while the page is still (beyond one entrance
 * under two seconds, which is why WCAG 2.2.2 asks for no pause control). The
 * loop stops when the picture has settled or left the screen.
 *
 * Canvas 2D rather than WebGL: a few dozen cards with live text need no GPU
 * pipeline, no dependency, and draw the same on a machine without one. It is
 * `aria-hidden` with its host; the beats beside it carry the story in words.
 */
export function FilmCanvas({ heldScore }: { heldScore: string }) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const countRef = useRef<HTMLElement>(null);
  const labelRef = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    const stage = canvas?.parentElement;
    const track = canvas?.closest<HTMLElement>("[data-film]");
    const context = canvas?.getContext("2d", { willReadFrequently: false });
    if (!canvas || !stage || !track || !context) return;

    const film = buildFilm();
    const followed = new Set(film.threads.flat());
    const beats = [...track.querySelectorAll<HTMLElement>("[data-film-beat]")];
    const copies = beats.map((beat) => beat.querySelector<HTMLElement>("[data-film-copy]"));
    const period = track.querySelector<HTMLElement>("[data-film-period]");
    const reducedQuery = window.matchMedia("(prefers-reduced-motion: reduce)");

    const style = getComputedStyle(canvas);
    const ground = rgb(context, style.getPropertyValue("--background"));
    const ink = rgb(context, style.getPropertyValue("--foreground"));
    const brand = style.getPropertyValue("--brand");
    const text = style.getPropertyValue("--foreground");
    const mono = style.getPropertyValue("--font-mono") || "monospace";
    const sans = style.fontFamily || "sans-serif";
    const shade = (tone: number) => shades[Math.round(clamp01(tone) * (SHADES - 1))] ?? text;
    const shades = Array.from({ length: SHADES }, (_, i) => {
      const channel = (c: number) => Math.round(mix(ground[c] ?? 0, ink[c] ?? 0, i / (SHADES - 1)));
      return `rgb(${String(channel(0))} ${String(channel(1))} ${String(channel(2))})`;
    });

    let width = 0;
    let height = 0;
    let ratio = 1;
    let shown = 0;
    let settled = false;
    let visible = false;
    let frame = 0;
    let last = 0;
    let introStart = 0;
    let lastCount = -1;
    const pointer = { x: 0, y: 0, tx: 0, ty: 0 };

    const resize = () => {
      ratio = Math.min(2, window.devicePixelRatio || 1);
      width = stage.clientWidth;
      height = stage.clientHeight;
      canvas.width = Math.round(width * ratio);
      canvas.height = Math.round(height * ratio);
      context.setTransform(ratio, 0, 0, ratio, 0, 0);
    };

    const draw = (p: number, intro: number, exit: number, still: boolean) => {
      const narrow = width <= 800;
      const unit = narrow
        ? Math.min(width / 15.4, (height * (still ? 0.9 : 0.56)) / 15)
        : Math.min((width * (still ? 0.9 : 0.56)) / 16.5, height / 18.6);
      const focus = {
        x: narrow || still ? width / 2 : width * 0.7,
        y: narrow && !still ? height * 0.32 : height * 0.5,
      };
      // On a phone the headline is above the scattered blocks and the link
      // below them, so the opening cloud is a band between the two.
      const opening = narrow && !still ? 1 - ramp(p, 0.1, 0.7) : 0;
      const bandShift = opening * height * 0.27;
      const cloudShift = -opening * OPENING_SHIFT * unit;
      const bandSquash = 1 - opening * 0.68;

      const view = rotation(0.1 + pointer.y * 0.12, -0.3 + p * 0.045 + pointer.x * 0.2, 0);

      context.clearRect(0, 0, width, height);
      context.lineJoin = "round";

      // While matches are being found, the cards not being followed step back.
      const found = ramp(p, 2.3, 2.85);
      const pulled = ramp(p, 3.12, 3.5);
      const following = found * (1 - pulled);

      const drawn = film.cards.map((card, index): Drawn | null => {
        const { from, t } = moveProgress(p, card.delay);
        const a = card.poses[from];
        const b = card.poses[from + 1];
        if (!a || !b || isFolded(card, p)) return null;
        const arrive = ramp(intro, card.delay * 0.5, card.delay * 0.5 + 0.5);
        const size = mix(a.size, b.size, t) * arrive;
        if (size < 0.02) return null;
        const [ox = 0, oy = 0, oz = 0] = apply(
          view,
          mix(a.offset[0], b.offset[0], t),
          mix(a.offset[1], b.offset[1], t),
          mix(a.offset[2], b.offset[2], t),
        );
        // A small lift in the middle of a move: cards travel, not slide.
        const lift = a === b ? 0 : Math.sin(t * Math.PI) * (0.4 + card.delay);
        const spread = 1 + (1 - arrive) * 0.9;
        const x = mix(a.at[0], b.at[0], t) * spread + ox;
        const y = mix(a.at[1], b.at[1], t) * spread - oy - lift;
        const near = CAMERA / (CAMERA - oz);
        const turn = rotation(
          mix(a.turn[0], b.turn[0], t) + (1 - arrive) * 0.9,
          mix(a.turn[1], b.turn[1], t),
          mix(a.turn[2], b.turn[2], t),
        );
        const at = (i: number) => turn[i] ?? 0;
        return {
          card,
          x: focus.x + cloudShift + x * unit * near,
          y: focus.y + bandShift + y * unit * near * bandSquash,
          depth: oz + lift,
          scale: (unit * near * size) / 100,
          light: mix(a.light, b.light, t) * (followed.has(index) ? 1 : 1 - following * 0.62),
          right: apply(view, at(0), at(3), at(6)),
          up: apply(view, at(1), at(4), at(7)),
          out: apply(view, at(2), at(5), at(8)),
        };
      });
      /** A point on a card, given in the card's own units from its centre. */
      const onCard = (it: Drawn, x: number, y: number): Point => ({
        x: it.x + ((it.right[0] ?? 0) * x - (it.up[0] ?? 0) * y) * it.scale,
        y: it.y + (-(it.right[1] ?? 0) * x + (it.up[1] ?? 0) * y) * it.scale,
      });

      const paint = (it: Drawn) => {
        const { width: w, height: h, radius, edge } = CARD;
        const face = faceAt(it.card, p);
        const golden = face === "golden";
        const front = (it.out[2] ?? 0) >= 0;
        const lit = Math.abs(
          (it.out[0] ?? 0) * LIGHT[0] + (it.out[1] ?? 0) * LIGHT[1] + (it.out[2] ?? 0) * LIGHT[2],
        );
        // Tones run from the page (0) to its ink (1), so `light` can fade a
        // card towards the page without letting what is behind show through.
        const tone = (value: number) => shade(value * it.light);
        const body = golden ? 0.72 + 0.26 * lit : 0.09 + 0.09 * lit;
        const strong = golden ? 0.03 : 0.98;
        const soft = golden ? 0.3 : 0.68;

        context.save();
        context.transform(
          (it.right[0] ?? 0) * it.scale,
          -(it.right[1] ?? 0) * it.scale,
          -(it.up[0] ?? 0) * it.scale,
          (it.up[1] ?? 0) * it.scale,
          it.x,
          it.y,
        );
        const outline = () => {
          context.beginPath();
          context.roundRect(-w / 2, -h / 2, w, h, radius);
        };
        // The card's thickness: its far side, a little behind.
        const inverse = context.getTransform();
        const side = front ? -edge : edge;
        context.setTransform(
          new DOMMatrix([
            inverse.a,
            inverse.b,
            inverse.c,
            inverse.d,
            inverse.e + (it.out[0] ?? 0) * side * it.scale * ratio,
            inverse.f - (it.out[1] ?? 0) * side * it.scale * ratio,
          ]),
        );
        outline();
        context.fillStyle = tone(golden ? 0.5 : 0.32);
        context.fill();
        context.setTransform(inverse);
        outline();
        context.fillStyle = tone(body);
        context.fill();
        context.strokeStyle = tone(golden ? 1 : 0.36);
        context.lineWidth = 2.5;
        context.stroke();

        if (front) {
          const profile = it.card[face];
          context.translate(-w / 2, -h / 2);
          // A contact's portrait: head and shoulders in a circle.
          const [cx, cy, r] = [AVATAR.x + w / 2, AVATAR.y + h / 2, AVATAR.radius];
          context.save();
          context.beginPath();
          context.arc(cx, cy, r, 0, Math.PI * 2);
          context.fillStyle = tone(golden ? 0.12 : 0.38);
          context.fill();
          context.clip();
          context.beginPath();
          context.arc(cx, cy - 4, 6, 0, Math.PI * 2);
          context.ellipse(cx, cy + 14.5, 11, 10.5, 0, 0, Math.PI * 2);
          context.fillStyle = tone(golden ? 0.96 : 0.88);
          context.fill();
          context.restore();

          context.textAlign = "left";
          context.fillStyle = tone(strong);
          context.font = `600 25px ${sans}`;
          context.fillText(clip(profile.name, 18), 58, 31);
          context.fillStyle = tone(golden ? 0.8 : 0.26);
          context.fillRect(18, 56, w - 36, 2);
          context.fillStyle = tone(soft);
          context.font = `500 17px ${mono}`;
          context.fillText(clip(profile.email, 29), 18, 93);
          context.fillText(profile.phone, 18, 122);
          context.font = `500 14px ${mono}`;
          context.fillText(
            golden ? "Golden record" : (FILM_SOURCES[it.card.source] ?? ""),
            18,
            171,
          );
        }
        context.restore();
      };

      const dot = (point: Point, radius: number) => {
        context.beginPath();
        context.arc(point.x, point.y, radius, 0, Math.PI * 2);
        context.fillStyle = brand;
        context.fill();
      };
      /** The part of the straight thread a→b between `tail` and `head`, a dot leading. */
      const thread = (a: Point, b: Point, tail: number, head: number, radius = 3) => {
        if (head <= tail || head <= 0) return;
        const end = { x: mix(a.x, b.x, head), y: mix(a.y, b.y, head) };
        context.beginPath();
        context.moveTo(mix(a.x, b.x, tail), mix(a.y, b.y, tail));
        context.lineTo(end.x, end.y);
        context.strokeStyle = brand;
        context.lineWidth = 1.5;
        context.stroke();
        dot(end, radius);
      };
      const label = (value: string, x: number, y: number, alpha: number) => {
        if (alpha <= 0.01) return;
        context.globalAlpha = alpha;
        context.font = `500 ${narrow ? "10" : "12"}px ${mono}`;
        context.textAlign = "center";
        context.fillStyle = text;
        context.fillText(value, x, y);
        context.globalAlpha = 1;
      };
      const plane = (at: readonly [number, number]): Point => ({
        x: focus.x + at[0] * unit,
        y: focus.y + at[1] * unit,
      });

      const cards = drawn
        .filter((it): it is Drawn => it !== null)
        .sort((a, b) => a.depth - b.depth);
      const trace = ramp(p, LAST_BEAT - 0.5, LAST_BEAT - 0.08);
      const [goldenIndex = -1, ...originals] = film.traced;
      const golden = drawn[goldenIndex];
      // At the last beat the wall of golden records steps back, and the threads
      // run between it and the record being traced.
      const behind = (it: Drawn) => trace > 0 && it.card.person !== LEAD;
      for (const it of cards) if (behind(it)) paint(it);
      if (golden && trace > 0) {
        for (const index of originals) {
          const to = drawn[index];
          if (to) thread(golden, to, 0, trace, 0);
        }
        if (exit > 0 && !still) {
          const root = plane([0, 4.9]);
          thread(root, { x: root.x, y: height + 8 }, 0, exit, 5);
        }
      }
      for (const it of cards) if (!behind(it)) paint(it);

      // Scatter → sources: the headline's full stop runs down a thread to a
      // node, and splits to the four systems it is about to sort.
      const node = plane([0, -0.2]);
      const leave = ramp(p, 1.12, 1.5);
      if (period && !still && p < 1.6) {
        const box = period.getBoundingClientRect();
        const bounds = canvas.getBoundingClientRect();
        const from = {
          x: box.left + box.width / 2 - bounds.left,
          y: box.top + box.height / 2 - bounds.top,
        };
        thread(from, node, Math.max(leave, ramp(p, 0.55, 0.95)), ramp(p, 0.06, 0.42), 5);
      }
      const branch = ramp(p, 0.4, 0.82);
      if (p < 1.6) {
        for (const anchor of SOURCE_ANCHORS) thread(node, plane(anchor), leave, branch, 4);
      }
      const named = ramp(p, 0.72, 0.95) * (1 - ramp(p, 3.12, 3.35));
      FILM_SOURCES.forEach((name, i) => {
        const at = SOURCE_ANCHORS[i];
        if (at) {
          const place = plane([at[0], at[1] + 3.75]);
          label(name, place.x, place.y, named);
        }
      });

      // Match: threads find the same person across systems, then draw them in.
      film.threads.forEach(([a, b], i) => {
        const [from, to] = [drawn[a], drawn[b]];
        if (!from || !to || found === 0 || pulled === 1) return;
        const late = (i % 5) / 10;
        const start = onCard(from, AVATAR.x, AVATAR.y);
        dot(start, 4 * following);
        thread(start, onCard(to, AVATAR.x, AVATAR.y), pulled, ramp(found, late, late + 0.5), 4);
      });

      // Review: a taut thread holds the close pair apart until it is decided.
      const holding = ramp(p, 3.72, 3.95) * (1 - ramp(p, 4.2, 4.45));
      const [left, right] = [drawn[film.held[0]], drawn[film.held[1]]];
      if (holding > 0 && left && right) {
        const start = onCard(left, CARD.width / 2, 0);
        const end = onCard(right, -CARD.width / 2, 0);
        dot(start, 4 * holding);
        thread(start, end, 0, holding, 4);
        label(
          `Match ${heldScore}`,
          (left.x + right.x) / 2,
          Math.max(left.y, right.y) + unit * 2.05,
          holding,
        );
      }

      const count = standingRecords(film, p);
      if (count !== lastCount) {
        lastCount = count;
        if (countRef.current) countRef.current.textContent = String(count);
      }
      if (labelRef.current) {
        labelRef.current.textContent = p > LAST_BEAT - 1.4 ? "golden records" : "contact records";
      }
      stage.dataset.beat = String(Math.round(p));
    };

    const measure = () => {
      const middle = (window.innerHeight + 64) / 2;
      const centers = beats.map((beat) => {
        const box = beat.getBoundingClientRect();
        return box.top + box.height / 2 - middle;
      });
      // The opening beat is the top of the page, whatever its height or a banner's.
      if (centers[0] !== undefined) centers[0] = Math.max(centers[0], -window.scrollY);
      const past = -(centers[centers.length - 1] ?? 0);
      return { p: playhead(centers), exit: ramp(past / window.innerHeight, 0.04, 0.6) };
    };

    const step = (now: number) => {
      frame = 0;
      const dt = Math.min(64, now - (last || now));
      last = now;
      if (!introStart) introStart = now;
      const intro = clamp01((now - introStart) / INTRO_MS);
      const { p, exit } = measure();
      shown += (p - shown) * (1 - Math.exp(-dt / 110));
      pointer.x += (pointer.tx - pointer.x) * (1 - Math.exp(-dt / 220));
      pointer.y += (pointer.ty - pointer.y) * (1 - Math.exp(-dt / 220));
      settled =
        intro === 1 &&
        Math.abs(p - shown) < 0.0008 &&
        Math.abs(pointer.tx - pointer.x) + Math.abs(pointer.ty - pointer.y) < 0.002;
      if (settled) shown = p;
      draw(shown, intro, exit, false);
      // Each beat's copy is only opaque around its own moment.
      copies.forEach((copy, i) => {
        if (!copy) return;
        copy.style.opacity = String(1 - ramp(Math.abs(p - i), 0.28, 0.46));
        // How far the playhead is from this beat; a phone drifts the pinned
        // caption by it, so captions glide through instead of cutting (film.css).
        copy.style.setProperty("--film-drift", String(Math.max(-0.5, Math.min(0.5, p - i))));
      });
      if (settled) last = 0;
      else wake();
    };
    const wake = () => {
      if (!frame && visible && !reducedQuery.matches) frame = requestAnimationFrame(step);
    };

    const reset = () => {
      resize();
      if (reducedQuery.matches) {
        cancelAnimationFrame(frame);
        frame = 0;
        for (const copy of copies) {
          copy?.style.removeProperty("opacity");
          copy?.style.removeProperty("--film-drift");
        }
        draw(LAST_BEAT, 1, 0, true);
      } else {
        wake();
      }
    };
    const move = (event: PointerEvent) => {
      if (event.pointerType !== "mouse") return;
      pointer.tx = event.clientX / window.innerWidth - 0.5;
      pointer.ty = event.clientY / window.innerHeight - 0.5;
      wake();
    };

    const sizes = new ResizeObserver(reset);
    const sight = new IntersectionObserver(([entry]) => {
      visible = entry?.isIntersecting ?? false;
      wake();
    });
    // A reader who lands mid-page (Back, a #hash) starts where the scroll is.
    shown = measure().p;
    sizes.observe(stage);
    sight.observe(stage);
    window.addEventListener("scroll", wake, { passive: true });
    window.addEventListener("pointermove", move, { passive: true });
    reducedQuery.addEventListener("change", reset);
    return () => {
      cancelAnimationFrame(frame);
      sizes.disconnect();
      sight.disconnect();
      window.removeEventListener("scroll", wake);
      window.removeEventListener("pointermove", move);
      reducedQuery.removeEventListener("change", reset);
    };
  }, [heldScore]);

  return (
    <>
      <canvas ref={canvasRef} />
      <p className="film-count">
        <strong ref={countRef} />
        <span ref={labelRef} />
      </p>
    </>
  );
}
