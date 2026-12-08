import Link from "next/link";
import { INFO_EMAIL } from "@/lib/site/contacts";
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
        eyebrow="Legal · Last updated 8 December 2026"
        title="Refund policy"
        lead="DupeZero does not currently accept payments through this website. If you signed up for a free account, there is no charge to refund."
      />
      <Section id="plans" title="Paid plans">
        <p className="page-section-intro">
          You can compare paid plans on our{" "}
          <Link className="story-text-link" href="/pricing">
            pricing page
          </Link>
          . We plan to use Stripe when online payments become available. If you have a separate
          written order with DupeZero, check it for the cancellation and refund terms that apply to
          that order.
        </p>
      </Section>
      <Section id="request" title="Billing and cancellation questions">
        <p className="page-section-intro">
          If you see a charge you believe came from DupeZero, or want to ask about cancellation,
          email{" "}
          <a className="story-text-link" href={`mailto:${INFO_EMAIL}`}>
            {INFO_EMAIL}
          </a>
          . Include a short description and an order reference if you have one. Leave out card
          numbers, bank details and customer records.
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
