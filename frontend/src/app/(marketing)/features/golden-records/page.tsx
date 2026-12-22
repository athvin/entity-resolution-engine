import Link from "next/link";

import {
  Bullets,
  CtaBand,
  DEMO,
  Note,
  Page,
  PageIntro,
  pageMetadata,
  Related,
  Section,
} from "@/components/marketing/pages/page-kit";
import { ProductScreenshot } from "@/components/marketing/pages/examples";
import { ProvenanceExplorer } from "@/components/marketing/provenance-explorer";
import { GoldenRulesProvider, RuleDesk } from "@/components/marketing/scene/golden-rules";
import { WayBack } from "@/components/marketing/scene/way-back";

export const dynamic = "force-static";

export const metadata = pageMetadata({
  path: "/features/golden-records",
  title: "Golden Records From Duplicate Customer Data",
  description:
    "Build one golden record per person or company with field rules you choose, trace every value to its source, and write it back to Salesforce or export it.",
});

export default function GoldenRecordsPage() {
  return (
    <Page
      testId="page-golden-records"
      crumb={{ path: "/features/golden-records", label: "Golden records" }}
    >
      <PageIntro
        morph="/features/golden-records"
        eyebrow="Feature / Golden records"
        title="One record you can trust, built from the ones you have."
        lead="Finding duplicates is half the job. The other half is deciding which email, phone number and address the surviving record should carry. DupeZero does that field by field, by rules you set."
        primary={DEMO}
        secondary={{ href: "/integrations", label: "See integrations" }}
      />

      <GoldenRulesProvider>
        <Section
          id="assembled"
          eyebrow="Set the rules"
          title="One golden record, built by your rules."
          intro={
            <>
              <p>
                Salesforce, a CSV upload and the API each hold Meridian Supply, and they disagree.
                Pick a rule for each field and drag the sources into the order you trust them. The
                golden record rebuilds value by value, each value marked with the source it came
                from, and beside it is the configuration that does the same through the API.
              </p>
              <p>
                Or ask which rule should win each field and which source to trust most. The
                suggestion comes from how full, valid and consistent each source&apos;s values are,
                with a reason in numbers, shown beside your rules. Accept any part, and the record
                shows what it does before anything is published. The model sees statistics, never
                values, and only when AI is on for your organisation; otherwise the suggestion comes
                from the statistics alone. The records and the statistics are illustrative.
              </p>
            </>
          }
        >
          <RuleDesk />
        </Section>

        <Section
          id="rules"
          title="More rules than these four."
          intro={<p>Each field can follow its own rule. Among them:</p>}
        >
          <Bullets
            items={[
              "The most recent value, or the most common one.",
              "The most complete value, or the longest or shortest.",
              "The value from the source you trust most.",
              "The highest or lowest number.",
              "Every value combined, for fields that hold lists.",
              "Fields that belong together, such as the parts of an address, taken from the same record.",
            ]}
          />
        </Section>

        <Section
          id="trace"
          title="Every record keeps its sources."
          intro={
            <p>
              Open a golden record to see each source record behind it and its history of changes:
              when records joined and when one was split out. The original values stay attached.
              Trace any field of the record you just built.
            </p>
          }
        >
          <ProvenanceExplorer />
          <ProductScreenshot screen="golden" />
        </Section>
      </GoldenRulesProvider>

      <Section
        id="out"
        title="Clean records go where they are needed."
        intro={
          <>
            <p>
              Golden records are written back into your Salesforce org, each change previewed,
              approved and recorded in a journal that can undo it.
            </p>
            <p>
              Every other system takes them as a CSV download of a filtered set, up to 10,000 per
              download, or hears by signed webhook when records are created, merged or split.
            </p>
          </>
        }
      >
        <WayBack />
      </Section>

      <div className="page-salesforce">
        <Note title="Working in Salesforce?">
          Turn several Leads, Contacts or Accounts into one record. See how to{" "}
          <Link href="/solutions/roles/salesforce-admins" className="article-link">
            resolve duplicate Salesforce records
          </Link>{" "}
          from first match to approved merge.
        </Note>
      </div>

      <CtaBand
        title="See your golden records."
        body="We will build them from a sample of your data."
        primary={DEMO}
      />
      <Related
        links={[
          { href: "/features/matching", label: "Matching" },
          { href: "/features/review", label: "Review" },
          { href: "/integrations", label: "Integrations" },
        ]}
      />
    </Page>
  );
}
