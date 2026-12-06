import Link from "next/link";
import { Page, PageIntro, pageMetadata, Section } from "@/components/marketing/pages/page-kit";

export const dynamic = "force-static";
export const metadata = pageMetadata({
  path: "/legal/refunds",
  title: "Refund policy",
  description: "How to ask about a DupeZero charge, cancellation or refund.",
  unlisted: true,
});

export default function RefundsPage() {
  return (
    <Page testId="page-legal-refunds" crumb={{ path: "/legal/refunds", label: "Refund policy" }}>
      <PageIntro
        eyebrow="Legal · Last updated 5 December 2026"
        title="Refund policy"
        lead="For a paid order, refund eligibility, cancellation deadlines and any credits depend on your order or subscription agreement and the rights the law gives you."
      />
      <Section id="request" title="Ask about a charge or request a refund">
        <p className="page-section-intro">
          Use the{" "}
          <Link className="story-text-link" href="/contact">
            contact page
          </Link>{" "}
          and include the invoice or order reference and a short explanation. Leave out card
          numbers, bank details and customer records. If you have questions before ordering, you can
          use the same address to ask which terms would apply.
        </p>
      </Section>
      <Section id="rights" title="Your statutory rights">
        <p className="page-section-intro">
          You keep any cancellation, refund or other rights that applicable law gives you and that
          an agreement cannot limit.
        </p>
      </Section>
    </Page>
  );
}
