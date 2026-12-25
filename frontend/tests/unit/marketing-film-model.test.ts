import { describe, expect, it } from "vitest";

import {
  BEATS,
  buildFilm,
  faceAt,
  LAST_BEAT,
  playhead,
  standingRecords,
} from "@/components/marketing/film/film-model";
import { FILM_SOURCES, LEAD, PEOPLE } from "@/components/marketing/film/film-people";
import { LEAD_CLOSE_SCORE } from "@/components/marketing/film/held-score";
import { MERIDIAN_THRESHOLDS } from "@/components/marketing/scene/meridian";

const film = buildFilm();
const records = film.cards.filter((card) => !card.original);

describe("the record film", () => {
  it("gives every person one primary record and at most one per system", () => {
    expect(records.filter((card) => card.primary)).toHaveLength(PEOPLE.length);
    const keys = records.map((card) => `${String(card.person)}:${String(card.source)}`);
    expect(new Set(keys).size).toBe(records.length);
    expect(new Set(records.map((card) => card.source)).size).toBe(FILM_SOURCES.length);
  });

  it("uses only fictional contact details, and never one number for two people", () => {
    for (const { golden, records: held } of PEOPLE) {
      for (const { email, phone } of [golden, ...held.flatMap((r) => [r.raw, r.clean])]) {
        expect(email.toLowerCase()).toMatch(/@[a-z]+\.example$/);
        expect(phone.replace(/\D/g, "")).toMatch(/^1?31255501\d\d$/);
      }
    }
    expect(new Set(PEOPLE.map((p) => p.golden.phone)).size).toBe(PEOPLE.length);
  });

  it("poses every card at every beat", () => {
    for (const card of film.cards) expect(card.poses).toHaveLength(BEATS.length);
  });

  it("only ever joins records of one person", () => {
    for (const [a, b] of [...film.threads, film.held]) {
      expect(film.cards[a]?.person).toBe(film.cards[b]?.person);
      expect(a).not.toBe(b);
    }
  });

  it("counts down to one record per person, holding the close pair until review ends", () => {
    expect(standingRecords(film, 0)).toBe(records.length);
    expect(standingRecords(film, BEATS.indexOf("match"))).toBe(records.length);
    expect(standingRecords(film, BEATS.indexOf("review"))).toBe(PEOPLE.length + 1);
    expect(standingRecords(film, BEATS.indexOf("golden"))).toBe(PEOPLE.length);
    expect(standingRecords(film, LAST_BEAT)).toBe(PEOPLE.length);
  });

  it("shows raw values, then clean ones, then golden, and the held pair waits", () => {
    const [pair] = film.held;
    const other = film.cards.find((card) => card.person !== LEAD);
    const lead = film.cards[pair];
    if (!lead || !other) throw new Error("no cards");
    const faces = (card: typeof lead) => BEATS.map((_, beat) => faceAt(card, beat));
    expect(faces(other)).toEqual(["raw", "raw", "clean", "clean", "golden", "golden", "golden"]);
    expect(faces(lead)).toEqual(["raw", "raw", "clean", "clean", "clean", "golden", "golden"]);
  });

  it("holds a pair whose score really does land between the thresholds", () => {
    expect(Number(LEAD_CLOSE_SCORE)).toBeGreaterThanOrEqual(MERIDIAN_THRESHOLDS.review);
    expect(Number(LEAD_CLOSE_SCORE)).toBeLessThan(MERIDIAN_THRESHOLDS.autoJoin);
  });

  it("traces the lead's golden record to each of her originals", () => {
    expect(film.traced).toHaveLength(1 + (PEOPLE[LEAD]?.records.length ?? 0));
    expect(film.traced.slice(1).every((i) => film.cards[i]?.original)).toBe(true);
  });

  it("puts the playhead on a beat when that beat is centred", () => {
    expect(playhead([0, 900, 1800])).toBe(0);
    expect(playhead([-900, 0, 900])).toBe(1);
    expect(playhead([-450, 450, 1350])).toBeCloseTo(0.5);
    expect(playhead([300, 1200])).toBe(0);
    expect(playhead([-2000, -900])).toBe(1);
  });
});
