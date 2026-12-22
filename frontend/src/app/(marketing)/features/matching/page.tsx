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
import { MappingDesk } from "@/components/marketing/scene/mapping-desk";
import { MatchingStage } from "@/components/marketing/scene/matching-stage";
import { SceneBeats, ScrollScene } from "@/components/marketing/scene/scroll-scene";
import { TryAPair } from "@/components/marketing/scene/try-a-pair";

export const dynamic = "force-static";

export const metadata = pageMetadata({
  path: "/features/matching",
  title: "Duplicate Record Matching You Can Explain",
  description:
    "Match duplicate people and companies with rules you can read: value cleanup, exact and fuzzy comparisons, hard rules, and weights learned from your own data.",
});

/**
 * The scene's five beats, one per section below, each linking to it: the
 * scene is the overview, the sections keep the detail. Every claim is one
 * this page already makes.
 */
const SCORED_BEATS = [
  {
    title: "Clean the values first.",
    body: (
      <>
        A website becomes its domain, emails lose their capitals and plus tags, US and Canadian
        phone numbers take one format, and a legal suffix you chose to ignore is dropped. The
        originals stay.{" "}
        <a className="story-text-link" href="#cleanup">
          How values are cleaned
        </a>
      </>
    ),
  },
  {
    title: "Compare each field its own way.",
    body: (
      <>
        Each field gets a level: exact, close, different, or missing on one side.{" "}
        <a className="story-text-link" href="#compare">
          The ways to compare
        </a>
      </>
    ),
  },
  {
    title: "Settle the rules before the score.",
    body: (
      <>
        A rule no score can override is checked first. This one keeps records at different addresses
        apart; here it does not apply.{" "}
        <a className="story-text-link" href="#rules">
          Rules
        </a>
      </>
    ),
  },
  {
    title: "Weigh the evidence.",
    body: (
      <>
        Each level carries a weight your data teaches the model, and a shared rare name counts for
        more than a shared common one.{" "}
        <a className="story-text-link" href="#learning">
          How the weights are learned
        </a>
      </>
    ),
  },
  {
    title: "Decide at each score.",
    body: (
      <>
        Above your auto-join threshold the records join; in the band below it a person decides. This
        pair lands at 0.93.{" "}
        <a className="story-text-link" href="#thresholds">
          Thresholds
        </a>
      </>
    ),
  },
];

export default function MatchingPage() {
  return (
    <Page testId="page-matching" crumb={{ path: "/features/matching", label: "Matching" }}>
      <PageIntro
        morph="/features/matching"
        eyebrow="Feature / Matching"
        title="Matching rules you can read, and change."
        lead="Map each source onto your dataset, by hand or with AI's suggestions. Duplicates rarely match exactly, so DupeZero then cleans the values and compares them the way you tell it to, until the rows that are one company are one record."
        primary={DEMO}
        secondary={{ href: "/features/review", label: "See how review works" }}
      />

      <Section
        id="map"
        eyebrow="Map a source"
        title="Accounts: one golden record per account."
        intro={
          <>
            <p>
              A dataset holds one kind of record, companies or people, and keeps one golden record
              for each. Each source is mapped onto it once: which column is the company name, which
              the phone, and which names each row.
            </p>
            <p>
              Every source is checked against that grain. Drop the contacts file on this Accounts
              dataset: it maps cleanly, and the check still flags it, naming the column that repeats
              and the person columns. It warns; it does not block.
            </p>
            <p>
              Drag a column onto an attribute, or ask AI to analyse the file: it proposes the record
              id from the file&apos;s statistics, suggests the mapping with a reason for each, and
              reports the grain check. Check each suggestion before you go on, then find the
              accounts. Both files are illustrative.
            </p>
          </>
        }
      >
        <MappingDesk />
      </Section>

      <Section
        id="scored"
        eyebrow="Watch a pair being scored"
        title="One pair, five steps, one decision."
        intro={
          <p>
            Which rows are one account is decided a pair at a time. Scroll through the steps every
            pair of records goes through. The records and weights are illustrative.
          </p>
        }
      >
        <ScrollScene name="matching" beats={SCORED_BEATS.length} stage={<MatchingStage />}>
          <SceneBeats beats={SCORED_BEATS} />
        </ScrollScene>
      </Section>

      <Section
        id="cleanup"
        title="Clean the values before comparing them."
        intro={
          <p>
            Each record keeps its original values. The cleaned copies are used to compare. Where a
            source needs more, write your own cleanup rules and try them on its values first:{" "}
            <Link className="story-text-link" href="/features/data-prep">
              Data prep
            </Link>
            .
          </p>
        }
      >
        <Bullets
          items={[
            "Emails are lower-cased, plus tags are removed, and placeholder addresses are ignored.",
            "Websites are reduced to their domain: no scheme, no www, no capitals.",
            "US and Canadian phone numbers are put in one format.",
            "Names are normalised, and common nicknames are recognised, so Bob can match Robert.",
            "Addresses are split into parts, such as number and street, so they can be compared part by part.",
            "Words you choose to ignore, such as legal suffixes in company names, are dropped.",
          ]}
        />
      </Section>

      <Section id="compare" title="Compare each field the way it deserves.">
        <CardGrid
          items={[
            {
              title: "Exact and near spelling",
              body: "Exact agreement, similar spelling, or a set number of typos. Useful for names and company names.",
            },
            {
              title: "Dates and numbers",
              body: "Dates within a number of days, or with the day and month swapped. Numbers within an amount or a percentage.",
            },
            {
              title: "Places",
              body: "Address parts compared one by one: street, city, region and postcode.",
            },
            {
              title: "Emails",
              body: "Compare the whole address, or just the part before or after the @.",
            },
          ]}
        />
      </Section>

      <Section
        id="rules"
        title="Set rules no score can override."
        intro={
          <p>
            Some decisions should not be left to a score. Require a field to agree before two
            records can match, or rule a pair out whatever else agrees.
          </p>
        }
      />

      <Section
        id="learning"
        title="Let your data set the weights."
        intro={
          <>
            <p>
              Not every agreement means the same. Two records sharing an email says more than two
              sharing a city. DupeZero trains a statistical model on your records to learn how much
              each field tells it, and you can improve it by labelling example pairs as the same or
              different.
            </p>
            <p>
              Rare values count for more: a shared uncommon surname is stronger evidence than a
              shared common one.
            </p>
          </>
        }
      />

      <Section
        id="thresholds"
        title="Decide what happens at each score."
        intro={
          <p>
            Set the score above which records join automatically and the band below it that waits
            for a person. Everything under that band stays separate.
          </p>
        }
      >
        <Note title="Limits worth knowing">
          Phone numbers are standardised for the United States and Canada; other numbers are left
          out of phone comparisons. Matching by how a name sounds is not supported.
        </Note>
      </Section>

      <Section
        id="try"
        eyebrow="Try it"
        title="Change the evidence, watch the decision."
        intro={<p>Flip how each field compares. The weights are illustrative.</p>}
      >
        <TryAPair />
      </Section>

      <div className="page-salesforce">
        <Note title="Working in Salesforce?">
          The same rules find duplicate Leads, Contacts and Accounts in your org. See{" "}
          <Link href="/solutions/roles/salesforce-admins" className="article-link">
            Salesforce duplicate management
          </Link>{" "}
          with DupeZero.
        </Note>
      </div>

      <CtaBand
        title="Try your rules on your records."
        body="We will set up matching with a sample of your data."
        primary={DEMO}
      />
      <Related
        links={[
          { href: "/features/data-prep", label: "Data prep" },
          { href: "/features/review", label: "Review" },
          { href: "/features/golden-records", label: "Golden records" },
          { href: "/resources/matching-rules-explained", label: "Matching rules, explained" },
        ]}
      />
    </Page>
  );
}
