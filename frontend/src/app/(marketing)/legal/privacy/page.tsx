import Link from "next/link";

import { INFO_EMAIL } from "@/lib/site/contacts";

import {
  Bullets,
  Page,
  PageIntro,
  pageMetadata,
  Section,
} from "@/components/marketing/pages/page-kit";

export const dynamic = "force-static";

export const metadata = pageMetadata({
  path: "/legal/privacy",
  title: "Privacy policy",
  description:
    "What information DupeZero collects, why, who processes it on our behalf, and how to reach us about it.",
  unlisted: true,
});

export default function PrivacyPage() {
  return (
    <Page testId="page-legal-privacy" crumb={{ path: "/legal/privacy", label: "Privacy policy" }}>
      <PageIntro
        eyebrow="Legal · Last updated 8 December 2026"
        title="Privacy policy"
        lead="DupeZero operates this website and service, primarily for businesses. This policy explains how we handle personal information and how to contact us about it."
      />

      <Section id="roles" title="Whose information we handle">
        <Bullets
          items={[
            "DupeZero handles enquiries, account information and website and workspace diagnostics. We decide how to use this information to answer requests, run the service and keep it secure.",
            "Your organisation decides which customer records to send for deduplication and how to use the results. We process those records on its behalf to provide the service. DupeZero platform administrators can enter a workspace under a time-limited role. Starting that access creates an audit entry.",
          ]}
        />
      </Section>

      <Section id="collect" title="What we collect">
        <Bullets
          items={[
            "Your display name, email address, workspace and role. If you choose Google sign-in, we also receive a Google account identifier and verified identity information.",
            "For password accounts, we store a password hash to verify sign-in.",
            "Which workspace tours you have been offered, started, finished or skipped, and the step you reached, so each workspace offers its tour once and a tour can pick up where you left it.",
            "Whether you asked us to email you product updates, and when you chose.",
            "A record of actions taken in your organisation, such as sign-ins, reviews and rule changes, kept in an audit log your organisation's admins can see.",
            "The customer records, field mappings, rules and review decisions your organisation creates.",
            "Messages you send us. When you send an enquiry from your email app, we receive your sender address and the message you send. When you use the contact form, we receive the name, reply address, topic and message you provide. Please leave customer records and sensitive details out of enquiries.",
          ]}
        />
      </Section>

      <Section id="cookies" title="Cookies">
        <p className="page-section-intro">
          We use cookies for sign-in and to remember your privacy choices. You can separately opt in
          to remembering your dataset, measuring workspace interactions and counting public page
          visits. To see what each option records, how long cookies last or to withdraw consent,
          open{" "}
          <Link className="story-text-link" href="/legal/cookies">
            cookies and privacy choices
          </Link>
          .
        </p>
      </Section>

      <Section id="use" title="How we use it">
        <Bullets
          items={[
            "To provide DupeZero: to sign you in, resolve your organisation's records and show the results.",
            "To keep the service secure, including limiting repeated sign-in attempts and recording actions in the audit log.",
            "To send email the service needs, such as invitations and password resets.",
            "With your permission, to email you product updates. You can stop at any time in Settings.",
            "To answer your messages and administer the service. Technical request logs, security reports and usage counts help us diagnose failures and protect accounts. Optional workspace interaction analytics helps us understand which controls people use. If you separately allow public page counts, we log only the page path to measure readership.",
          ]}
        />
        <p className="page-section-intro">
          We do not sell personal information, and we do not use your organisation's customer
          records for any purpose other than providing the service to your organisation.
        </p>
      </Section>

      <Section id="basis" title="Why we process personal information">
        <p className="page-section-intro">
          Where data protection law requires a legal basis, we process information to provide the
          service under our agreements, for our legitimate interests in answering enquiries and
          operating and protecting the service, and to meet legal obligations. We rely on your
          choice for optional workspace analytics, public page counts, dataset memory and product
          update emails. Your organisation is responsible for the legal basis for the records it
          submits.
        </p>
      </Section>
      <Section id="processors" title="Who processes it for us">
        <Bullets
          items={[
            "Amazon Web Services provides US hosting, storage, backups and service email. Cloudflare provides DNS for our domain and Google Workspace handles incoming mail. Choosing Google sign-in takes you to Google to authenticate.",
            "Amazon Bedrock, part of Amazon Web Services, runs the Anthropic Claude model behind DupeZero's optional AI features. It receives data only if your organisation turns AI on. If your organisation uses its own Anthropic key, those requests go to Anthropic instead.",
          ]}
        />
      </Section>

      <Section id="retention" title="How long we keep it">
        <p className="page-section-intro">
          Account information and your organisation's records are kept while your organisation uses
          DupeZero. Audit log entries are kept for at least 400 days. The application deletes its
          queued copy of a contact-form enquiry 30 days after delivery or recovery. For enquiries,
          the relevant period otherwise depends on the time needed to handle the request and any
          related contractual or legal obligations. To ask about retention or have information
          removed, write to us and we will confirm what will be removed and when.
        </p>
      </Section>

      <Section id="rights" title="Your choices">
        <p className="page-section-intro">
          Depending on where you live, you can ask for access, correction, deletion, restriction or
          portability of your information, object to certain uses, or complain to your local data
          protection authority. If your question is about customer records your organisation sent
          us, we will work with your organisation, because it decides how those records are used.
        </p>
      </Section>

      <Section id="contact" title="Contact">
        <p className="page-section-intro">
          DupeZero is based in Miami, Florida. For privacy questions or requests about your personal
          information, email{" "}
          <a href={`mailto:${INFO_EMAIL}`} className="story-text-link">
            {INFO_EMAIL}
          </a>
          . If we change this policy, we will update the date at the top of this page.
        </p>
      </Section>
    </Page>
  );
}
