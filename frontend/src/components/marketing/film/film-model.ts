import { FILM_SOURCES, LEAD, LEAD_CLOSE_PAIR, PEOPLE, type Profile } from "./film-people";

/**
 * The home page's record film: where every contact card is at every beat.
 *
 * Each card is one source record; each person owns one to four of them, at
 * most one from each system. The film moves the same cards from scattered, to four
 * untidy systems, to four clean ones, and folds the duplicates into one golden
 * record per person. Counts shown on screen are read from this model, so the
 * number and the picture cannot disagree.
 *
 * Fictional and illustrative: never a throughput, accuracy or match-rate claim.
 * Pure and deterministic, so it is unit-tested without a canvas.
 */

/** Beats, in order. The index is the film's playhead position. */
export const BEATS = [
  "scatter",
  "sources",
  "standardize",
  "match",
  "review",
  "golden",
  "trace",
] as const;
export const LAST_BEAT = BEATS.length - 1;
const REVIEW = BEATS.indexOf("review");
const MATCH = BEATS.indexOf("match");

type Vec = readonly [number, number, number];

/** One card's place at one beat. `at` is on the screen plane; `offset` turns with the camera. */
export type Pose = {
  at: readonly [number, number];
  offset: Vec;
  turn: Vec;
  size: number;
  /** 1 is full strength; lower steps back towards the page. */
  light: number;
};

export type Card = {
  person: number;
  source: number;
  raw: Profile;
  clean: Profile;
  golden: Profile;
  /** The person's first record: the one still counted once duplicates fold in. */
  primary: boolean;
  /** Held for a person's decision at the review beat. */
  held: boolean;
  /** An original drawn beside its golden record at the last beat. */
  original: boolean;
  /** 0–1: how late this card leaves on each move, so a move reads as a flow. */
  delay: number;
  poses: readonly Pose[];
};

export type Film = {
  cards: readonly Card[];
  /** Card indices joined by a thread at the match beat. */
  threads: readonly (readonly [number, number])[];
  /** The pair held for a person at the review beat. */
  held: readonly [number, number];
  /** The traced golden record, then its originals. */
  traced: readonly number[];
};

/** Where each system's cards sit on the stage, in units from its focus. */
export const SOURCE_ANCHORS = [
  [-4, -3.9],
  [4, -3.9],
  [-4, 3.4],
  [4, 3.4],
] as const;
/** The opening cloud sits right of the stage's focus, clear of the headline. */
export const OPENING_SHIFT = 3.8;
const TRACE_ORIGINALS = [
  [-4.9, 4.1],
  [0, 4.9],
  [4.9, 4.1],
] as const;

const WALL = 4;
const FLIP = Math.PI * 2;
const STILL: Vec = [0, 0, 0];

function random(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** Golden records hang as a wall, WALL across; `scale` shrinks it in place. */
function wallOffset(person: number, scale: number, depth = 0): Vec {
  // The lead is drawn from the middle of the wall, not its corner.
  const slot = person === LEAD ? 5 : person <= 5 ? person - 1 : person;
  const x = (slot % WALL) - (WALL - 1) / 2;
  const y = (WALL - 1) / 2 - Math.floor(slot / WALL);
  return [x * 3.62 * scale, y * 2.16 * scale, depth];
}

export function buildFilm(seed = 7): Film {
  const next = random(seed);
  const spread = (range: number) => (next() * 2 - 1) * range;

  const perSource = FILM_SOURCES.map(
    (_, source) => PEOPLE.flatMap((p) => p.records).filter((r) => r.source === source).length,
  );
  const filled = FILM_SOURCES.map(() => 0);

  const cards = PEOPLE.flatMap((who, person) =>
    who.records.map(({ source, raw, clean }, copy): Card => {
      const slot = filled[source] ?? 0;
      filled[source] = slot + 1;
      const last = Math.max(1, (perSource[source] ?? 1) - 1);
      const step = Math.min(0.46, 4 / last);
      const anchor = SOURCE_ANCHORS[source] ?? SOURCE_ANCHORS[0];
      const lead = person === LEAD;
      const held = lead && LEAD_CLOSE_PAIR.some((i) => i === copy);
      // A deck fanned downwards, so every card's name stays in sight.
      const deck: Pose = {
        at: anchor,
        offset: [0, (last / 2 - slot) * step, (slot - last / 2) * 0.2],
        turn: [0, FLIP, 0],
        size: 0.94,
        light: 1,
      };
      return {
        person,
        source,
        raw,
        clean,
        golden: who.golden,
        primary: copy === 0,
        held,
        original: false,
        delay: next(),
        poses: [
          {
            at: [OPENING_SHIFT + spread(5), 0.9 + spread(6.2)],
            offset: [0, 0, spread(6)],
            turn: [spread(0.55), spread(0.75), spread(0.5)],
            size: 0.5 + next() * 0.42,
            light: 0.7 + next() * 0.3,
          },
          {
            at: anchor,
            offset: [spread(1.5), (last / 2 - slot) * step * 0.9 + spread(0.5), spread(1.6)],
            turn: [spread(0.3), spread(0.4), spread(0.42)],
            size: 0.8 + next() * 0.12,
            light: 1,
          },
          deck,
          deck,
          lead
            ? {
                at: [copy === LEAD_CLOSE_PAIR[1] ? 3.35 : -3.35, 4.3],
                offset: [0, 0, copy === 0 ? 0.1 : 0],
                turn: [0, FLIP, 0],
                size: 1.45,
                light: 1,
              }
            : {
                at: [0, -2.5],
                offset: wallOffset(person, 0.8),
                turn: [0, FLIP * 2, 0],
                size: 0.8,
                light: 1,
              },
          {
            at: [0, 0.4],
            offset: wallOffset(person, 1),
            turn: [0, FLIP * 2, 0],
            size: 1,
            light: 1,
          },
          lead
            ? { at: [0, -3.7], offset: STILL, turn: [0, FLIP * 2, 0], size: 1.85, light: 1 }
            : {
                at: [0, 0.4],
                offset: wallOffset(person, 1.1, -7),
                turn: [0, FLIP * 2, 0],
                size: 1.1,
                light: 0.13,
              },
        ],
      };
    }),
  );

  // The lead's originals come back out of her golden record at the last beat.
  const leadCards = cards.flatMap((card, i) => (card.person === LEAD ? [i] : []));
  const goldenPoses = cards[leadCards[0] ?? 0]?.poses ?? [];
  const originals = leadCards.flatMap((index, i): Card[] => {
    const card = cards[index];
    if (!card) return [];
    const poses = goldenPoses.map((pose): Pose => ({ ...pose, size: 0 }));
    poses[LAST_BEAT] = {
      at: TRACE_ORIGINALS[i] ?? TRACE_ORIGINALS[0],
      offset: STILL,
      turn: [0, FLIP * 2, 0],
      size: 1.25,
      light: 1,
    };
    return [{ ...card, primary: false, held: false, original: true, delay: 0.5 + i * 0.25, poses }];
  });

  // A few people's records are followed across the systems, not all of them:
  // enough to see the matching, few enough to follow a thread.
  const threads = PEOPLE.flatMap((_, person): (readonly [number, number])[] => {
    if (person % 5 !== 0) return [];
    const own = cards.flatMap((card, i) => (card.person === person ? [i] : []));
    return own.slice(1).map((to, i) => [own[i] ?? to, to] as const);
  });

  return {
    cards: [...cards, ...originals],
    threads,
    held: [leadCards[LEAD_CLOSE_PAIR[0]] ?? 0, leadCards[LEAD_CLOSE_PAIR[1]] ?? 0],
    traced: [leadCards[0] ?? 0, ...originals.map((_, i) => cards.length + i)],
  };
}

export const clamp01 = (v: number) => Math.max(0, Math.min(1, v));
/** 0 before `from`, 1 after `to`, smooth between. */
export function ramp(v: number, from: number, to: number): number {
  const t = clamp01((v - from) / (to - from));
  return t * t * (3 - 2 * t);
}

/** The part of a move spent travelling; the rest holds the beat still while it is read. */
const MOVE_START = 0.14;
const MOVE_LENGTH = 0.44;
const MOVE_STAGGER = 0.28;

/** A card's progress from beat `Math.floor(p)` to the next, at playhead `p`. */
export function moveProgress(p: number, delay: number): { from: number; t: number } {
  const from = Math.min(LAST_BEAT - 1, Math.max(0, Math.floor(p)));
  const start = MOVE_START + delay * MOVE_STAGGER;
  return { from, t: ramp(p - from, start, start + MOVE_LENGTH) };
}

/** The move on which a card becomes golden: the close pair waits for its decision. */
const turnsGoldenFrom = (card: Card) => (card.person === LEAD ? REVIEW : MATCH);
/** The move on which a duplicate lands on its person's first record. */
const foldsFrom = (card: Card) => (card.held ? REVIEW : MATCH);

/** True once a duplicate has landed on its person's first record. */
export function isFolded(card: Card, p: number): boolean {
  if (card.primary || card.original) return false;
  const { from, t } = moveProgress(p, card.delay);
  return from > foldsFrom(card) || (from === foldsFrom(card) && t > 0.96);
}

/** Which side of the record a card shows. It changes while the card is edge-on. */
export function faceAt(card: Card, p: number): "raw" | "clean" | "golden" {
  if (card.original) return "raw";
  const { from, t } = moveProgress(p, card.delay);
  const at = from + (t > 0.5 ? 1 : 0);
  if (at > turnsGoldenFrom(card)) return "golden";
  return at >= BEATS.indexOf("standardize") ? "clean" : "raw";
}

/** Records still standing apart at playhead `p`: all of them, falling to one per person. */
export function standingRecords(film: Film, p: number): number {
  return film.cards.filter((card) => !card.original && !isFolded(card, p)).length;
}

/**
 * The playhead for a scroll position: beat `i` when beat i's centre is at the
 * viewport's. `centers` are the beats' centres relative to the viewport centre.
 */
export function playhead(centers: readonly number[]): number {
  for (let i = 0; i < centers.length; i++) {
    const here = centers[i] ?? 0;
    if (here > 0) {
      const before = centers[i - 1];
      return before === undefined ? 0 : i - here / (here - before);
    }
  }
  return Math.max(0, centers.length - 1);
}
