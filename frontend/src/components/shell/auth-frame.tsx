import Link from "next/link";
import type { ReactNode } from "react";

import { DocumentLink } from "@/components/document-link";
/**
 * The frame around sign in, invite and reset: the form on one side and, from
 * `lg`, the product's one picture on the other.
 *
 * These pages are the hand-off from the marketing site, so they open with its
 * words and its object: three source records behind the golden record they
 * became, the same Meridian Supply the site follows. Below `lg` the panel is
 * not rendered at all and the form is the whole page, as it was.
 *
 * The figure is decoration and hidden from assistive tech; the two lines of
 * copy are real text. The golden record is the page's one inverted surface.
 */
export function AuthFrame({ children }: { children: ReactNode }) {
  return (
    <main className="grid min-h-dvh lg:grid-cols-[minmax(0,1.1fr)_minmax(0,1fr)]">
      <section
        aria-label="About DupeZero"
        className="hidden flex-col justify-between gap-12 border-r p-12 lg:flex"
        data-testid="auth-panel"
      >
        <p className="text-brand-ink font-mono text-[11px] font-medium tracking-[0.14em] uppercase">
          Independent records. A connected world.
        </p>
        <div className="flex flex-col gap-10">
          <p className="text-5xl leading-[1.05] font-medium tracking-tighter">
            <span className="block">Your sources.</span>
            <span className="block">Your rules.</span>
            <span className="text-muted-foreground block">Records you can trust.</span>
          </p>
          <div aria-hidden="true" className="flex max-w-sm flex-col">
            {["Salesforce", "CSV upload", "API"].map((source, index) => (
              <div
                key={source}
                className="bg-muted rounded-t-xl border border-b-0 px-4 py-2 font-mono text-[11px] font-medium tracking-[0.14em] uppercase"
                style={{ marginInline: `${String((3 - index) * 10)}px` }}
              >
                {source}
              </div>
            ))}
            <div className="bg-foreground text-background flex flex-col gap-1 rounded-xl p-5">
              <span className="font-mono text-[11px] font-medium tracking-[0.14em] uppercase">
                Golden record · E-1042
              </span>
              <span className="text-xl tracking-tight">Meridian Supply</span>
              <span className="font-mono text-sm">accounts@meridiansupply.example</span>
              <span className="font-mono text-xs">from API</span>
            </div>
          </div>
        </div>
        <p className="text-muted-foreground text-sm">
          Resolve. Review. Reconcile. Every connection has a reason.
        </p>
      </section>
      <div className="bg-muted/40 flex flex-col items-center justify-center gap-3 p-4">
        {children}
        <nav
          aria-label="Legal"
          className="text-muted-foreground flex flex-wrap justify-center gap-x-4 text-sm"
        >
          <DocumentLink
            className="inline-flex min-h-11 items-center underline"
            href="/legal/privacy"
          >
            Privacy policy
          </DocumentLink>
          <DocumentLink className="inline-flex min-h-11 items-center underline" href="/legal/terms">
            Terms and conditions
          </DocumentLink>
          <Link className="inline-flex min-h-11 items-center underline" href="/legal/cookies">
            Cookie choices
          </Link>
        </nav>
      </div>
    </main>
  );
}
