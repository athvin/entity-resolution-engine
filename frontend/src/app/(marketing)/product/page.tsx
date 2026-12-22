import {
  CardGrid,
  CtaBand,
  DEMO,
  Note,
  Page,
  PageIntro,
  pageMetadata,
  Related,
  Section,
} from "@/components/marketing/pages/page-kit";
import { ExampleMapping, ProductScreenshot } from "@/components/marketing/pages/examples";
import { PipelineBuilder } from "@/components/marketing/scene/pipeline-builder";
import { SceneBeats, ScrollScene } from "@/components/marketing/scene/scroll-scene";
import { SplitFigure } from "@/components/marketing/scene/split-figure";
import { WorkflowStage } from "@/components/marketing/scene/workflow-stage";
import { JsonLd, ORGANIZATION_ID, SOFTWARE_ID } from "@/components/marketing/seo";
import { canonicalUrl } from "@/lib/site/routes";
import { CONNECT_NOTE } from "@/components/marketing/pages/solutions-content";

export const dynamic = "force-static";

/** The page's lead: also the SoftwareApplication description, so the two match. */
const LEAD =
  "DupeZero finds the records that describe the same person or company, shows you why it thinks so, builds one trusted record from them, and hands that clean record on: written back into Salesforce, or sent to your other systems as exports and signed webhooks. It is made for the people who look after customer and company data: CRM admins, revenue operations and the data teams behind them.";

/**
 * The product overview and the step-by-step walkthrough, on one page. The old
 * /how-it-works URL redirects to #how-it-works here (next.config.ts).
 */
export const metadata = pageMetadata({
  path: "/product",
  title: "Entity Resolution Platform for Customer Data",
  description:
    "How DupeZero works, step by step: connect Salesforce and your other systems, resolve duplicate records, review the close calls, and keep one golden record.",
});

/** The seven steps, as the workflow scene's beats: the copy the page has always had. */
const HOW_IT_WORKS = [
  {
    title: "Create a dataset",
    body: "A dataset holds one kind of record, people or companies, with its own sources, rules and results. Keep separate cleanups in separate datasets.",
  },
  {
    title: "Bring your records in",
    body: "Connect your Salesforce org with the DupeZero app, connect another system through its API, or upload a CSV file. Each one becomes a source in the dataset.",
  },
  {
    title: "Map the fields",
    body: "Tell DupeZero which field is which: names, emails, phone numbers, addresses, company names and websites. If your organisation has turned on AI features, it can suggest the mapping for you to check.",
  },
  {
    title: "Set the matching rules",
    body: "Choose the fields to compare and how strictly, any fields that must agree, and two thresholds: the score above which records join automatically, and the band that goes to a person.",
  },
  {
    title: "Run",
    body: "Runs work in the background. Follow their progress, cancel or resume them, and schedule them to repeat. After the first full run, later runs can process only what is new or changed.",
  },
  {
    title: "Review the close calls",
    body: "Pairs between your thresholds wait in a review queue with the evidence for and against each match. Accept, reject, or merge by hand; a wrong merge can be split apart later.",
  },
  {
    title: "Send clean data back",
    body: "DupeZero writes the resolved records back into your Salesforce org, after a preview and an approval, through a journal that can undo them. Your other systems read golden records through the API, take them as CSV downloads, or hear by signed webhook when runs finish and records change.",
  },
];

export default function ProductPage() {
  return (
    <Page testId="page-product" crumb={{ path: "/product", label: "Product" }}>
      <JsonLd
        data={{
          "@type": "SoftwareApplication",
          "@id": SOFTWARE_ID,
          name: "DupeZero",
          description: LEAD,
          applicationCategory: "BusinessApplication",
          operatingSystem: "Web",
          url: canonicalUrl("/product"),
          publisher: { "@id": ORGANIZATION_ID },
        }}
      />
      <PageIntro
        eyebrow="Product"
        title="One record for every customer, and the reasons behind it."
        lead={LEAD}
        primary={DEMO}
        secondary={{ href: "#how-it-works", label: "See how it works" }}
      />

      <Section
        id="problem"
        title="Duplicates cost more than storage."
        intro={
          <p>
            When one customer lives in three records, their calls, emails and opportunities are
            split between them. Two reps work the same lead. Reports count one company twice.
            Campaigns reach the same person more than once, or miss them because the record that was
            filtered is the incomplete one.
          </p>
        }
      >
        <SplitFigure />
      </Section>

      <Section id="what" title="What DupeZero does">
        <CardGrid
          morph
          items={[
            {
              title: "Data prep",
              body: "Profiles every delivery as it lands and finds the values that will trip matching. Try cleanup rules on the real values, and see what each one changes before you publish it.",
              href: "/features/data-prep",
            },
            {
              title: "Matching",
              body: "Tidies names, emails, phone numbers and addresses, then compares the fields you choose, with rules you control and a model that learns from your data.",
              href: "/features/matching",
            },
            {
              title: "Review",
              body: "Sends the uncertain pairs to a queue, with the evidence for and against each match. A person makes the call.",
              href: "/features/review",
            },
            {
              title: "Golden records",
              body: "Builds one record per person or company, with rules for which value wins, and keeps every source record it came from.",
              href: "/features/golden-records",
            },
            {
              title: "Integrations",
              body: "Brings records in from your Salesforce org and other connected systems, writes the clean records back into Salesforce, and sends them anywhere else as CSV downloads and signed webhooks.",
              href: "/integrations",
            },
          ]}
        />
      </Section>

      <Section
        id="pipeline"
        eyebrow="Build a dataset"
        title="One dataset. As many sources and destinations as it needs."
        intro={
          <p>
            Accounts takes records from Salesforce on a schedule, from your other systems whenever
            they push a change, and from the files you upload. Each run turns what has arrived into
            one golden record per account, and those go out: written back to Salesforce after your
            approval, read through the API, announced by signed webhook, or exported. Add or remove
            a piece, choose how often Salesforce is pulled, and play one example day. The records
            are illustrative; the calls are the ones you would send.
          </p>
        }
      >
        <PipelineBuilder />
      </Section>

      <Section
        id="how-it-works"
        eyebrow="How it works"
        title="From your records to a clean one, step by step."
      >
        <ScrollScene name="workflow" beats={HOW_IT_WORKS.length} stage={<WorkflowStage />}>
          <SceneBeats beats={HOW_IT_WORKS} />
        </ScrollScene>
        <ExampleMapping label="Example of mapping a new source: each field in your data is assigned a DupeZero field" />
        <ProductScreenshot screen="review" />
      </Section>

      <Section
        id="next-run"
        title="The next run remembers."
        intro={
          <p>
            Decisions you make in review are kept. If you record that two records are not the same,
            or always are, that rule holds on every later run and survives retraining of the
            matching model.
          </p>
        }
      >
        <Note title={CONNECT_NOTE.title}>{CONNECT_NOTE.body}</Note>
      </Section>

      <CtaBand
        title="See it with your own records."
        body="We will walk through a cleanup with a sample of your data."
        primary={DEMO}
        secondary={{ href: "/pricing", label: "See pricing" }}
      />
      <Related
        links={[
          { href: "/features/matching", label: "How matching works" },
          { href: "/solutions", label: "Solutions by role" },
          { href: "/security", label: "Security and data handling" },
          { href: "/faq", label: "FAQ" },
        ]}
      />
    </Page>
  );
}
