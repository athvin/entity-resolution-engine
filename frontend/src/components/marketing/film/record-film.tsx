import type { ReactNode } from "react";

import { LEAD_CLOSE_SCORE } from "./held-score";
import { FilmCanvas } from "./film-canvas";
import "./film.css";

/** The beats after the opening. Each `id` is a chapter (chapters.ts). */
const FILM_BEATS = [
  {
    id: "film-sources",
    title: "Every system keeps its own version.",
    body: "The same customer sits in your CRM, your files and your apps, written a little differently each time.",
  },
  {
    id: "film-standardize",
    title: "First, put them in the same words.",
    body: "Names, phones, domains and addresses are cleaned into one format to compare. The originals stay attached.",
  },
  {
    id: "film-match",
    title: "Then find who is who.",
    body: "Records are compared field by field, and every match carries the evidence that made it.",
  },
  {
    id: "film-review",
    title: "The close calls wait for you.",
    body: "Clear matches join on their own. The ones in between are held for review, under the policy you set.",
  },
  {
    id: "film-golden",
    title: "Many records in. One golden record each.",
    body: "Duplicates fold together, and your survivorship rules choose the values that remain.",
  },
  {
    id: "film-trace",
    title: "Nothing loses its source.",
    body: "Follow any value on a golden record back to the system it came from.",
  },
] as const;

/**
 * The home page's opening: the hero, then the product's story told by one
 * pinned picture the reader's scroll plays (film-canvas.tsx).
 *
 * A server component. The copy is ordinary flow content over a sticky stage,
 * so scrolling is never intercepted and the story is complete without
 * JavaScript. With reduced motion nothing pins: the hero, one still of the
 * final beat, then the beats as a plain grid (film.css).
 */
export function RecordFilm({ children }: { children: ReactNode }) {
  return (
    <section id="intro" className="film" data-film data-testid="marketing-hero">
      <div className="film-opening" data-film-beat>
        {children}
      </div>
      <div className="film-track" aria-hidden="true">
        <div className="film-stage" data-testid="film-stage">
          <FilmCanvas heldScore={LEAD_CLOSE_SCORE} />
        </div>
      </div>
      <ol className="film-beats">
        {FILM_BEATS.map((beat, i) => (
          <li key={beat.id} id={beat.id} className="film-beat" data-film-beat>
            {/* The rail is what a phone pins the caption inside (film.css); on
                wider screens it lays out as if it were not there. */}
            <div className="film-rail">
              <div className="film-copy" data-film-copy>
                <span className="film-index">
                  {String(i + 1).padStart(2, "0")} / {String(FILM_BEATS.length).padStart(2, "0")}
                </span>
                <h2>{beat.title}</h2>
                <p>{beat.body}</p>
              </div>
            </div>
          </li>
        ))}
      </ol>
    </section>
  );
}
