import {
  CardGrid,
  CtaBand,
  DEMO,
  Page,
  PageIntro,
  pageMetadata,
  Related,
  Section,
} from "@/components/marketing/pages/page-kit";
import { PolicyDesk } from "@/components/marketing/scene/review-policy";
import { Reviewer } from "@/components/marketing/scene/reviewer";

export const dynamic = "force-static";

export const metadata = pageMetadata({
  path: "/features/review",
  title: "Review and Merge Duplicate Records",
  description:
    "Review uncertain duplicates with the evidence in front of you, or let AI decide the ones it is sure about, within limits you set. Every decision holds on later runs.",
});

export default function ReviewPage() {
  return (
    <Page testId="page-review" crumb={{ path: "/features/review", label: "Review" }}>
      <PageIntro
        morph="/features/review"
        eyebrow="Feature / Review"
        title="The close calls go to a person, with the evidence."
        lead="Automatic merging is only safe for the clear cases. For the rest, DupeZero puts each pair in front of someone who knows the data, along with the reasons it might or might not be a match. If you choose, AI can decide the pairs it is sure about, and you can undo any decision it makes."
        primary={DEMO}
      />

      <Section
        id="decide"
        eyebrow="Try it"
        title="Make the call yourself."
        intro={
          <p>
            One pair from the review band, with its evidence. Decide it, then change your mind and
            watch the correction stick. The records are illustrative.
          </p>
        }
      >
        <Reviewer />
      </Section>

      <Section
        id="policy"
        eyebrow="Set the policy"
        title="Or let AI take the calls it is sure about."
        intro={
          <>
            <p>
              Each dataset has a review policy, and it is off unless an admin turns it on. Set to
              Recommend, AI answers each pair after a run, with its reasons, and a person decides.
              Set to Decide, it decides the pairs it is sure about, at a confidence you set, and
              leaves the rest for a person with its answer attached.
            </p>
            <p>
              Every decision is marked as the AI&apos;s, with its reasons, and a steward can undo
              it; the AI never decides an undone pair again. A run sends at most 200 pairs by
              default, and turning AI off for your organisation stops it. Unattended review runs on
              DupeZero&apos;s own AI key, not one you bring, so ask us to switch it on for you; an
              organisation using its own key keeps every pair for a person. Try the policy on the
              home page&apos;s three close calls; the pairs and the AI&apos;s answers are
              illustrative.
            </p>
          </>
        }
      >
        <PolicyDesk />
      </Section>

      <Section id="queue" title="A queue for the uncertain pairs.">
        <CardGrid
          items={[
            {
              title: "See why",
              body: "Each pair shows which fields agreed, which disagreed, and how much each one counted toward the score.",
            },
            {
              title: "Decide quickly",
              body: "Resolve pairs one at a time, or many at once when they share an obvious answer.",
            },
            {
              title: "Ask for a second opinion",
              body: "If your organisation turns on AI features, ask an AI model for a recommendation with its reasons. A dataset can also let AI decide the pairs it is sure about, at a confidence you set; each decision is marked as the AI's and can be undone.",
            },
          ]}
        />
      </Section>

      <Section id="fix" title="Fix a mistake without losing the history.">
        <CardGrid
          items={[
            {
              title: "Merge by hand",
              body: "Group records yourself when you know they belong together.",
            },
            {
              title: "Unmerge",
              body: "Split records out of a group that should not have formed. The history of the change is kept.",
            },
            {
              title: "Rules that stick",
              body: "Record that two records are always, or never, the same. The rule holds on every later run, and survives retraining.",
            },
          ]}
        />
      </Section>

      <Section
        id="roles"
        title="The right people make the call."
        intro={
          <p>
            Viewers can look at records and evidence. Stewards review, merge and correct, and can
            undo a decision the AI made. Admins change the rules, set each dataset&apos;s review
            policy and manage the organisation.
          </p>
        }
      />

      <CtaBand
        title="Review a real queue."
        body="See what your duplicates look like with the evidence beside them."
        primary={DEMO}
      />
      <Related
        links={[
          { href: "/features/data-prep", label: "Data prep" },
          { href: "/features/matching", label: "Matching" },
          { href: "/features/golden-records", label: "Golden records" },
          { href: "/resources/preparing-for-a-bulk-merge", label: "Preparing for a bulk merge" },
        ]}
      />
    </Page>
  );
}
