import { Suspense } from "react";

import { ContactForm } from "@/components/marketing/pages/contact-form";
import { Page, PageIntro, pageMetadata, Section } from "@/components/marketing/pages/page-kit";

import { INFO_EMAIL, SUPPORT_EMAIL } from "@/lib/site/contacts";

export const dynamic = "force-static";

export const metadata = pageMetadata({
  path: "/contact",
  title: "Contact DupeZero",
  description: "Request a demo, ask about pricing, or get help with your DupeZero account or API.",
});

export default function ContactPage() {
  return (
    <Page testId="page-contact" crumb={{ path: "/contact", label: "Contact" }}>
      <PageIntro
        eyebrow="Contact"
        title="Contact DupeZero."
        lead="Request a demo, ask about pricing, or get help with your account or integration."
      />
      <Section id="general" title="General and sales">
        <p className="page-section-intro">
          For demos, pricing, partnerships, and general inquiries, email{" "}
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
