import { ArrowDownRight } from "lucide-react";
import { HERO } from "./content";
import { RecordFilm } from "./film/record-film";

/** The headline's closing full stop is where the film's thread starts. */
function HeadlineLine({ line }: { line: string }) {
  if (!line.endsWith(".")) return line;
  return (
    <>
      {line.slice(0, -1)}
      <i className="film-period not-italic" data-film-period>
        .
      </i>
    </>
  );
}

export function Hero() {
  return (
    <RecordFilm>
      <div className="story-hero">
        <div className="story-hero-copy">
          <p className="story-eyebrow">Independent records. A connected world.</p>
          <h1>
            {HERO.headline.split("\n").map((line, i) => (
              <span key={line} className={i === 1 ? "story-muted" : ""}>
                <HeadlineLine line={line} />{" "}
              </span>
            ))}
          </h1>
          <p className="story-intro">
            Your sources. Your rules.
            <br />
            Records you can trust.
          </p>
        </div>
        <div className="story-hero-foot">
          <div className="story-jump-links">
            {/* A plain anchor, not next/link: the browser's own fragment
                navigation scrolls every time, with the page's smooth scroll and
                header offset, even when the URL already ends in #flow. */}
            <a href="#flow" data-explore-flow>
              Explore the flow <ArrowDownRight aria-hidden="true" />
            </a>
          </div>
        </div>
      </div>
    </RecordFilm>
  );
}
