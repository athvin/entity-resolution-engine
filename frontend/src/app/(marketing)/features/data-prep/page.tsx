import Link from "next/link";

import {
  Bullets,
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
import { PrepDesk } from "@/components/marketing/scene/prep-desk";

export const dynamic = "force-static";

export const metadata = pageMetadata({
  path: "/features/data-prep",
  title: "Data Cleansing and Profiling for CRM Records",
  description:
    "Profile every column as it lands, spot values that mean nothing, and try cleanup rules on real values before you publish them. Cleaner data, fewer missed duplicates.",
});

export default function DataPrepPage() {
  return (
    <Page testId="page-data-prep" crumb={{ path: "/features/data-prep", label: "Data prep" }}>
      <PageIntro
        morph="/features/data-prep"
        eyebrow="Feature / Data prep"
        title="See what a column holds, then clean it before it is matched."
        lead="Every delivery DupeZero receives is profiled as it lands: how full each column is, how many distinct values it holds, and which values stand in for nothing. Write cleanup rules against a sample of the real values, watch what each one changes, and publish only what you have seen work."
        primary={DEMO}
        secondary={{ href: "/features/matching", label: "See how matching works" }}
      />

      <Section
        id="prepare"
        eyebrow="Try it"
        title="Profile a column, then clean it."
        intro={
          <>
            <p>
              A partner&apos;s account list arrives as a CSV upload. Pick a field to see its column
              as the profile reports it, and what the profile found. Then add rules, the ones it
              suggests or your own, and watch every value change, rule by rule, down to what
              DupeZero compares.
            </p>
            <p>
              The file is illustrative, and so is AI&apos;s answer. The measures, the findings, the
              rules and their results are worked out the way the product works them out.
            </p>
          </>
        }
      >
        <PrepDesk />
      </Section>

      <Section
        id="profile"
        title="Every delivery is profiled as it lands."
        intro={
          <p>
            Whether it is an uploaded file or records from a connected system, each delivery is
            measured column by column before anything is matched, and the findings come first. The
            standardized records and the golden records can be profiled the same way.
          </p>
        }
      >
        <CardGrid
          items={[
            {
              title: "How full",
              body: "The share of rows with a value in each column. An empty cell is counted as blank, never as a value.",
            },
            {
              title: "How varied",
              body: "Distinct values, and how many are left once case and spacing are ignored. A big drop means one value spelled several ways.",
            },
            {
              title: "What it holds",
              body: "The most frequent values and their share, the lengths, and the types the values parse as. Stewards see the values; viewers see the counts.",
            },
            {
              title: "What to fix",
              body: "Checks that run on every profile, such as placeholder values standing in for nothing, each stated in a sentence with its numbers.",
            },
          ]}
        />
      </Section>

      <Section
        id="rules"
        title="Cleanup rules, tried on your values before they are published."
        intro={
          <p>
            Standardization already lower-cases and trims, reads US and Canadian phone numbers in
            any punctuation, and treats a short list of placeholders as missing. A cleanup rule is
            for what it does not do: an extension typed after a number, or a street spelled two
            ways.
          </p>
        }
      >
        <Bullets
          items={[
            "Trim spaces, change case, remove characters, replace text or a pattern, keep part of a value, or fill a blank one.",
            "A rule changes one field, before standardization, and a field's rules run in order. The original value is kept.",
            "The preview runs your draft on a sample of a source's real values, most frequent first, and shows each rule's output and the standardized result.",
            "A finding in the profile offers a rule ready to add, such as blanking placeholder values or normalising case and spacing.",
            "Admins write and publish rules, and stewards can see the preview. The next run applies a published rule to every record.",
            "The preview is also an API call, so a script can try a rule before it publishes one.",
          ]}
        />
      </Section>

      <Section
        id="ai"
        title="Or ask AI where to start."
        intro={
          <p>
            If your organisation turns on AI, analysing a delivered source proposes cleanup rules
            alongside its record key, its change-time column and its mapping. The model is sent each
            column&apos;s statistics and the shapes of its most frequent values, never a value, and
            it proposes only trimming, changing case or removing characters, each with its reason.
            Nothing is applied: you add the rules you want.
          </p>
        }
      >
        <Note title="Limits worth knowing">
          A rule works on one field at a time: joining or splitting fields is not supported. Phone
          numbers are standardized for the United States and Canada. AI analysis runs on your
          organisation&apos;s own AI provider key, or on DupeZero&apos;s once we switch it on for
          you.
        </Note>
      </Section>

      <div className="page-salesforce">
        <Note title="Working in Salesforce?">
          Cleaner values reveal duplicates that exact matching misses. See how{" "}
          <Link href="/solutions/roles/salesforce-admins" className="article-link">
            Salesforce data cleansing
          </Link>{" "}
          fits into finding and merging them.
        </Note>
      </div>

      <CtaBand
        title="Bring a messy file."
        body="We will profile a sample of your data with you and write the first rules together."
        primary={DEMO}
      />
      <Related
        links={[
          { href: "/features/matching", label: "Matching" },
          { href: "/features/golden-records", label: "Golden records" },
          { href: "/resources/matching-rules-explained", label: "Matching rules, explained" },
        ]}
      />
    </Page>
  );
}
