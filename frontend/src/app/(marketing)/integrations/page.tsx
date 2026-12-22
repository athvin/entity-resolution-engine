import {
  CardGrid,
  CtaBand,
  Note,
  Page,
  PageIntro,
  pageMetadata,
  Related,
  Section,
} from "@/components/marketing/pages/page-kit";
import { ConnectionsBoard } from "@/components/marketing/scene/connections-board";
import { RoundTripStage } from "@/components/marketing/scene/round-trip-stage";
import { SceneBeats, ScrollScene } from "@/components/marketing/scene/scroll-scene";

export const dynamic = "force-static";

export const metadata = pageMetadata({
  path: "/integrations",
  title: "Salesforce, API and CSV Integrations",
  description:
    "Connect Salesforce with the AppExchange app, other systems by API, or upload CSV files. Clean records go back to Salesforce, or out by CSV and signed webhook.",
});

/** The round trip's beats, in the words the sections below use. */
const ROUND_TRIP = [
  {
    title: "Records come in three ways.",
    body: "Your Salesforce org through the DupeZero app, other systems through their APIs, and CSV files you upload. Each connection is attached to the datasets it feeds.",
  },
  {
    title: "One way through.",
    body: "However a record arrives, it lands in the same dataset, is mapped to the same fields and resolved by the same rules.",
  },
  {
    title: "Clean records go out.",
    body: "Resolved records are written back into Salesforce. Every other system takes them as a CSV download, and hears about each change by signed webhook.",
  },
  {
    title: "The Salesforce round trip.",
    body: (
      <>
        The app pulls your records in, you review the close calls, and the clean records are written
        back to your org.{" "}
        <a className="story-text-link" href="#salesforce">
          How Salesforce fits
        </a>
      </>
    ),
  },
];

export default function IntegrationsPage() {
  return (
    <Page testId="page-integrations" crumb={{ path: "/integrations", label: "Integrations" }}>
      <PageIntro
        morph="/integrations"
        eyebrow="Integrations"
        title="Records in, clean records back."
        lead="DupeZero connects to the systems that hold your records, resolves the duplicates, writes the clean records back into Salesforce, and hands them to every other system as exports and signed webhooks."
        primary={{ href: "/contact", label: "Ask about your systems" }}
        secondary={{ href: "/docs", label: "Read the developer docs" }}
      />

      <Section
        id="connections"
        eyebrow="Connections"
        title="Connect once. Use it anywhere."
        intro={
          <p>
            A Salesforce connection belongs to your organisation: register it once, and any dataset
            can pull from it on a schedule or have its golden records written back to it. CSV files,
            API calls and signed webhooks are set up for each dataset. Drag a connection onto a
            dataset&apos;s in side or out side, or press In or Out on its card. The datasets are
            illustrative.
          </p>
        }
      >
        <ConnectionsBoard />
      </Section>

      <Section
        id="round-trip"
        eyebrow="Watch the round trip"
        title="In through one door, out to the systems that need it."
        intro={<p>Scroll through how a record travels. The records are illustrative.</p>}
      >
        <ScrollScene name="round-trip" beats={ROUND_TRIP.length} stage={<RoundTripStage />}>
          <SceneBeats beats={ROUND_TRIP} />
        </ScrollScene>
      </Section>

      <Section id="in" title="Bringing records in">
        <CardGrid
          items={[
            {
              title: "Salesforce",
              body: "Install the DupeZero app from the Salesforce AppExchange to connect your org. DupeZero pulls the objects and fields you map.",
            },
            {
              title: "Other systems, by API",
              body: "Your other systems push records through the API into the datasets they feed, and read the golden records back the same way.",
            },
            {
              title: "CSV upload",
              body: "Upload a CSV file as a source and map its columns to fields, for a one-off list or a system without an API.",
            },
          ]}
        />
      </Section>

      <Section id="out" title="Sending clean records out">
        <CardGrid
          items={[
            {
              title: "Back into Salesforce",
              body: "Once records are resolved, DupeZero writes them back into your Salesforce org: merges, updates and Lead conversions, each previewed, approved and recorded in a journal. Merges and updates can be undone; a Lead conversion is final.",
            },
            {
              title: "CSV download",
              body: "Download a filtered set of golden records as CSV, up to 10,000 per download.",
            },
            {
              title: "Webhooks",
              body: "DupeZero calls a URL you register when events happen: a run finishes or fails, a configuration is published, a review is resolved, or a record is created, merged or split. Each call is signed so you can check it came from us.",
            },
          ]}
        />
      </Section>

      <Section id="pricing" title="Connectors are included.">
        <Note title="Priced by records only">
          Standard connectors are included at no extra charge, and their setup is part of
          onboarding. You pay only for the total records you connect, added together across every
          system, never on the number of systems, connectors or orgs. Integration work built for
          your own system is a separate project: contact us for a quote.
        </Note>
      </Section>

      <Section id="salesforce" title="Salesforce">
        <Note title="How Salesforce fits">
          The DupeZero app connects your org. DupeZero pulls the records in, you review the close
          calls, and the clean records are written back to your org. Your other systems take the
          same golden records by export and signed webhook.
        </Note>
      </Section>

      <CtaBand
        title="Have a system we have not listed?"
        body="Tell us what you use and how records leave it."
        primary={{ href: "/contact", label: "Contact us" }}
      />
      <Related
        links={[
          { href: "/product#how-it-works", label: "How it works" },
          { href: "/features/golden-records", label: "Golden records" },
          { href: "/docs", label: "Developer docs" },
        ]}
      />
    </Page>
  );
}
