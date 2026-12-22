import Link from "next/link";

import { CLOSING_CTA } from "@/components/marketing/content";
import { Button } from "@/components/ui/button";
import { PORTAL_ENTRY_PATH } from "@/lib/site/routes";
import "./film/film.css";

/** The film's last shot: its dot opens into the page's one inverted surface. */
export function ClosingCta() {
  return (
    <section className="film-finale" data-testid="marketing-cta">
      <div className="film-finale-stage">
        <span className="film-finale-thread" aria-hidden="true" />
        <div className="film-finale-panel">
          <div>
            <h2>{CLOSING_CTA.heading}</h2>
            <p>{CLOSING_CTA.body}</p>
            <div className="film-finale-actions">
              <Button asChild size="lg">
                <Link href={PORTAL_ENTRY_PATH} data-testid="marketing-cta-closing">
                  {CLOSING_CTA.cta}
                </Link>
              </Button>
              <Link href="/docs" className="story-text-link">
                Read the developer docs →
              </Link>
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}
