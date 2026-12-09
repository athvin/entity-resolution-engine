import Link from "next/link";
import type { ReactNode } from "react";

import { DocumentLink } from "@/components/document-link";
import "@/components/marketing/story.css";
import "@/components/marketing/scene/scene.css";
import "./front-door.css";

/**
 * The front door's frame (#1403): `/login` with Google sign-in on, `/welcome`
 * and `/join`. The marketing site's story carried one step further, so the
 * first screen after dupezero.com reads as the same film.
 *
 * The marketing visual exception reaches exactly this far: the page sits
 * inside `.marketing-site`, so `story.css` tokens apply here, and nothing is
 * added to `globals.css`. In-app surfaces (coachmarks included) stay on the
 * app's own palette.
 *
 * From `lg` the stage takes the left column beside the card. Below it the
 * stage is a compact band above the card, or absent (`phoneStage="hidden"`)
 * where a form needs the whole of a phone's first screen. One DOM at every
 * width: the band is the same stage, laid out smaller, never different markup.
 */
export function FrontDoorFrame({
  door,
  stage,
  phoneStage = "band",
  children,
}: {
  door: "login" | "welcome" | "join";
  /** The scene column: an eyebrow, a figure and its caption. */
  stage: ReactNode;
  phoneStage?: "band" | "hidden";
  children: ReactNode;
}) {
  return (
    <main className="marketing-site front-door" data-door={door} data-testid={`front-door-${door}`}>
      <section
        aria-label="About DupeZero"
        className="front-door-stage"
        data-phone={phoneStage}
        data-testid="front-door-stage"
      >
        {stage}
      </section>
      <div className="front-door-main">
        {children}
        <nav aria-label="Legal" className="front-door-legal">
          <DocumentLink href="/legal/privacy">Privacy policy</DocumentLink>
          <DocumentLink href="/legal/terms">Terms and conditions</DocumentLink>
          <Link href="/legal/cookies">Cookie choices</Link>
        </nav>
      </div>
    </main>
  );
}

/** The stage's mono eyebrow: a fact about this moment, in the brand ink. */
export function FrontDoorEyebrow({ children }: { children: ReactNode }) {
  return <p className="front-door-eyebrow">{children}</p>;
}

/**
 * The stage's headline, in the marketing site's words and scale: real text,
 * from `lg` only (the phone band has room for the scene alone). The last line
 * is muted, as the site's hero sets it.
 */
export function FrontDoorHeadline({ lines }: { lines: readonly string[] }) {
  return (
    <p className="front-door-headline">
      {lines.map((line, index) => (
        <span key={line} data-muted={index === lines.length - 1 && lines.length > 1}>
          {line}
        </span>
      ))}
    </p>
  );
}
