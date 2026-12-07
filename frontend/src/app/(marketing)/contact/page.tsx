import { Suspense } from "react";

import { ContactForm } from "@/components/marketing/pages/contact-form";
import { CONTACT_SCENE } from "@/components/marketing/pages/figure-scenes";
import { Page, PageIntro, pageMetadata, Section } from "@/components/marketing/pages/page-kit";
import { ResolutionFigure } from "@/components/marketing/scene/resolution-figure";

import { INFO_EMAIL, SUPPORT_EMAIL } from "@/lib/site/contacts";

export const dynamic = "force-static";

export const metadata = pageMetadata({
  path: "/contact",
  title: "Contact and demo requests",
  description:
    "Request a DupeZero demo or ask a question about deduplicating your Salesforce records.",
});

export default function ContactPage() {
  return (
    <Page testId="page-contact" crumb={{ path: "/contact", label: "Contact" }}>
      <PageIntro
        eyebrow="Contact"
        title="Request a demo, or ask us anything."
        lead="Ask about a demo, a billing or privacy request, or an accessibility issue. For an accessibility issue, include the page and what you were trying to do."
      />
      <ResolutionFigure id="contact-resolution" scene={CONTACT_SCENE} />
      <Section id="general" title="General and sales">
        <p className="page-section-intro">
          For demos, pricing, billing, privacy and accessibility requests, and general inquiries,
          email{" "}
          <a href={`mailto:${INFO_EMAIL}`} className="story-text-link">
            {INFO_EMAIL}
          </a>
          .
        </p>
      </Section>
      <Section id="support" title="Product and account support">
        <p className="page-section-intro">
          For sign-in, product, and API help, email{" "}
          <a href={`mailto:${SUPPORT_EMAIL}`} className="story-text-link">
            {SUPPORT_EMAIL}
          </a>
          .
        </p>
      </Section>
      <Suspense fallback={null}>
        <ContactForm />
      </Suspense>
    </Page>
  );
}
