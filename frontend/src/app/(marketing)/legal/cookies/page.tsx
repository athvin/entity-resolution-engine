import { CookieSettings } from "@/components/marketing/pages/cookie-settings";
import {
  Bullets,
  Page,
  PageIntro,
  pageMetadata,
  Section,
} from "@/components/marketing/pages/page-kit";

export const dynamic = "force-static";
export const metadata = pageMetadata({
  path: "/legal/cookies",
  title: "Cookies and privacy choices",
  description: "Choose whether DupeZero remembers your dataset or measures workspace interactions.",
  unlisted: true,
});

export default function CookiesPage() {
  return (
    <Page
      testId="page-legal-cookies"
      crumb={{ path: "/legal/cookies", label: "Cookies and privacy choices" }}
    >
      <PageIntro
        eyebrow="Legal · Last updated 5 December 2026"
        title="Cookies and privacy choices"
        lead="You can browse, sign in and use your workspace with both optional features switched off. Change your choices here at any time."
      />
      <Section id="choices" title="Your choices">
        <p className="page-section-intro">
          Dataset memory saves the last dataset you opened for up to 30 days so you can return to
          it. Workspace analytics sends DupeZero the name of a control you used, how and when you
          used it, and a trace ID that connects it to related requests. Form entries and record
          values are excluded from these events.
        </p>
        <CookieSettings />
      </Section>
      <Section id="storage" title="What your browser stores">
        <Bullets
          items={[
            "Signing in sets a session cookie for up to 30 days. Choosing Google sign-in also uses a temporary cookie for up to 10 minutes. Completing a new Google account can require a second temporary cookie for up to 15 minutes.",
            "When you save the choices above, a first-party cookie remembers them for 180 days. Switching off dataset memory clears the saved dataset cookies. Switching off analytics stops new interaction reporting.",
            "When you choose a light or dark appearance in the app, the app saves that choice in browser storage. You can change it in the app or clear it in your browser’s site settings.",
            "The public pages serve their illustrations and demos from this site. They do not load advertising pixels, third-party analytics or embedded media players.",
          ]}
        />
      </Section>
    </Page>
  );
}
