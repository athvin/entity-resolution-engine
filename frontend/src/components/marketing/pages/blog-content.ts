import { SALESFORCE_POSTS } from "./blog-salesforce";
import type { ArticleSection } from "./resources-content";
import type { ResolutionScene } from "./solutions-content";

/**
 * Blog posts. Opinion and practice from the DupeZero team, written without
 * statistics or customer stories (none were supplied). Where a post describes
 * DupeZero it uses only what tests/verified-features.ts marks VERIFIED or the
 * owner has confirmed. Slugs must match MARKETING_PATHS in
 * src/lib/site/routes.ts; shown newest first. Dates are
 * display dates the owner chose, spread out, and not always the day a post was
 * written.
 */
export interface Post {
  slug: string;
  title: string;
  summary: string;
  /** The search title and description, where the page's own would be cut short. */
  seoTitle?: string;
  metaDescription?: string;
  /** An illustration under the introduction, described by its caption. */
  scene?: ResolutionScene;
  /** ISO date, shown on the page and used for ordering. */
  date: string;
  sections: readonly ArticleSection[];
  /** An optional call to action at the end of the post. */
  cta?: { href: string; label: string };
}

export const BLOG_BASE = "/blog";

const ALL_POSTS: readonly Post[] = [
  ...SALESFORCE_POSTS,
  {
    slug: "which-duplicates-should-a-person-decide",
    title: "Which duplicates should a person decide?",
    metaDescription:
      "Most duplicate pairs are easy to call. How to split the rest between automatic rules, AI and the people who know your data, and set your review thresholds.",
    summary:
      "Most pairs of records are easy to call. A few are not, and those are where wrong merges come from. How to split the work between automatic rules, AI and the people who know your data.",
    date: "2026-12-22",
    cta: { href: "/features/review", label: "Try a review decision" },
    sections: [
      {
        heading: "Three piles, not two",
        paragraphs: [
          "It is tempting to think of deduplication as a yes or no question: these two records are the same customer, or they are not. In practice there are three answers, and the third is “not sure”.",
          "Two records with the same email, phone number and surname can be joined without a meeting. Two that share only a city can be left alone. In between are the pairs that agree on some things and disagree on others, and no setting makes them go away.",
        ],
      },
      {
        heading: "What the middle looks like",
        paragraphs: [
          "Close calls tend to look alike from one team to the next. Each of these could be one customer or two, and the records alone may not settle it:",
        ],
        points: [
          "Two companies with nearly the same name at different addresses. One business that moved, or two that are unrelated?",
          "Two people with the same surname and the same phone number. One person using a nickname, or two members of a household?",
          "Two practices in the same building. One client entered twice, or neighbours?",
        ],
      },
      {
        heading: "Decide where the middle starts and ends",
        paragraphs: [
          "Every pair DupeZero compares gets a score, and you set two thresholds. Pairs above the upper one can merge without review. Pairs below the lower one stay apart. The band between them is your review queue.",
          "So the size of the queue is your choice. Start with a wide band and read what lands in it. If you keep approving everything near the top, lower the upper threshold a little. If you keep finding real matches near the bottom, lower the bottom one too. Think about which mistake costs you more: a duplicate you missed can be merged next week, while two customers wrongly joined may already have received each other's email.",
        ],
      },
      {
        heading: "Where AI helps, and where it should stop",
        paragraphs: [
          "Some close calls are only close because the score cannot read them the way a person would. AI can help with those, provided you decide how much it is allowed to do. In DupeZero it is off until you turn it on, dataset by dataset, and there are two ways to use it.",
          "Set to recommend, AI gives its answer and its reasons, and a person decides. Set to decide, it takes only the pairs it is sure about, at a confidence you choose, and leaves the rest in the queue. We switch on automatic decisions for you, so ask us when you are ready for them.",
          "A sensible order is to begin with recommendations, compare them with what your reviewers decide, and hand over the clear ones only once you trust the answers.",
        ],
      },
      {
        heading: "Make every decision easy to take back",
        paragraphs: [
          "People get close calls wrong, and so does AI. What matters is that a mistake is easy to see and easy to undo.",
          "In DupeZero each AI decision is marked as the AI's, with its reasons, and once someone undoes it the AI does not decide that pair again. A record that joined the wrong group can be unmerged, and the history of the change is kept. You can also record that two records are always, or never, the same, and that rule holds on every later run, so nobody has to answer the same question twice.",
        ],
      },
      {
        heading: "A first week with your queue",
        paragraphs: ["If you are setting up review for the first time, keep it small:"],
        points: [
          "Pick one dataset, and one or two people who know those customers.",
          "Start with a wide review band and read the evidence on each pair, not only the score.",
          "Write down why you kept a pair apart. The same reason will come up again.",
          "Adjust the thresholds after you have seen a run, not before.",
          "Consider AI last, once you know what a good decision looks like in your data.",
        ],
      },
    ],
  },
  {
    slug: "estimating-what-duplicates-cost",
    title: "Estimating what duplicates cost your team",
    summary:
      "You do not need a study to put a number on duplicates. A few honest inputs about your own team will do, as long as you know what each one means.",
    date: "2026-12-10",
    cta: { href: "/pricing#roi", label: "Try the ROI calculator" },
    sections: [
      {
        heading: "Why a rough number beats no number",
        paragraphs: [
          "Most teams know duplicates are a nuisance. Fewer can say what they cost, so a clean-up competes for time and budget against projects that arrive with a figure attached.",
          "An estimate does not have to be precise to be useful. It has to be honest about its inputs, so that anyone who disagrees can change one and see what happens.",
        ],
      },
      {
        heading: "Start with time",
        paragraphs: [
          "One cost is staff time spent searching for the right record, reconciling two histories, calling a lead a colleague already called, or fixing a report that counted a customer twice.",
          "Estimate how many people touch customer records, what a year of their time costs, and what share of it goes on working around bad data. Be conservative. If a small share of a large team's year is lost, the result is still large.",
        ],
      },
      {
        heading: "Then the records themselves",
        paragraphs: [
          "Duplicates also carry a direct cost: the same person mailed twice, a contract renewed against the wrong account, a record you pay to store and enrich more than once.",
          "Estimate what share of your records are duplicates, and what share of your data costs those duplicates cause. If you have never measured the duplicate rate, a sample is enough: take a few hundred records, check them by hand, and count.",
        ],
      },
      {
        heading: "Count only what you would get back",
        paragraphs: [
          "No tool resolves every duplicate, and some time spent on data will always be spent. So the saving is not the whole cost, only the part a clean-up would actually recover.",
          "Set that recovery rate lower than you hope, then compare the saving with the cost of the tool. If the case holds at a cautious rate, it will survive questions.",
        ],
      },
      {
        heading: "Run the numbers",
        paragraphs: [
          "Our pricing page has a savings calculator built on exactly these inputs. It starts from example values that you should replace with your own, and nothing you type leaves the page.",
        ],
      },
    ],
  },
  {
    slug: "leads-contacts-and-the-person-in-between",
    title: "Leads, Contacts and the person in between",
    summary:
      "The same person often sits in Salesforce as both a Lead and a Contact. Why it happens, why it matters, and how to find them.",
    date: "2026-12-01",
    sections: [
      {
        heading: "How one person becomes two records",
        paragraphs: [
          "A customer signs up for a webinar. The form creates a Lead, because forms usually do. But that person is already a Contact on an Account your team has worked for years.",
          "Nothing is broken, exactly. Each record was created correctly by the process that made it. The problem is that the two processes never compared notes.",
        ],
      },
      {
        heading: "Why it matters more than other duplicates",
        paragraphs: [
          "A Lead that duplicates a Contact gets treated as new business. It may be routed to a different owner, scored as a new prospect and sent a welcome sequence meant for strangers.",
          "Meanwhile the account owner never sees that their customer just asked for something. The activity lands on the Lead, so the Contact's history looks quieter than it really is.",
        ],
      },
      {
        heading: "Why simple checks miss them",
        paragraphs: [
          "Leads and Contacts are separate objects with different fields. Duplicate rules can compare one with the other, but only when someone has set them up to, and only for the records being saved. And the values rarely line up exactly: a personal email on the form, a work email on the Contact, a nickname in one place and the full name in the other.",
        ],
      },
      {
        heading: "Finding them",
        paragraphs: [
          "Treat Leads and Contacts as two sources describing the same set of people. In DupeZero, that means bringing both into one people dataset and resolving them together.",
          "Emails are cleaned before they are compared, so capitals and plus tags do not hide a match, and common nicknames are matched to full names. Each proposed match shows which fields agreed and which did not, so a person can decide the close calls. Then decide, case by case, whether to convert the Lead into the existing Contact or retire it; DupeZero can carry out an approved conversion in Salesforce.",
        ],
      },
    ],
  },
  {
    slug: "every-match-should-come-with-its-reasons",
    title: "Every match should come with its reasons",
    summary:
      "A score on its own is not a reason to merge two customers. Why we show the evidence behind every match, and what that changes for the people who decide.",
    date: "2026-11-20",
    sections: [
      {
        heading: "The problem with a number",
        paragraphs: [
          "Many deduplication tools tell you two records match with a confidence of, say, 92 per cent. What they rarely tell you is why.",
          "A number invites one of two responses. Either people trust it and merge, or they distrust it and check everything by hand. Neither is a good use of a reviewer, and neither helps when someone asks, months later, why two customers were joined.",
        ],
      },
      {
        heading: "What evidence looks like",
        paragraphs: [
          "Evidence means showing, field by field, what agreed, what disagreed and how much each counted. The names match once the nickname is recognised. The emails are the same once capitals and plus tags are removed. The phone numbers differ.",
          "With that in front of them, a reviewer is not judging a number. They are judging the same facts the matching used, and they can see at a glance when a match rests on something weak.",
        ],
      },
      {
        heading: "Why it changes review",
        paragraphs: [
          "When people can see the reasons, they decide faster and disagree less. They also learn where the rules are too strict or too loose, which is the information you need to tune them.",
          "And a decision made on evidence can be explained later. That matters to whoever has to answer for the data, whether that is an admin, an operations lead or an auditor.",
        ],
      },
      {
        heading: "How DupeZero does it",
        paragraphs: [
          "Every pair DupeZero proposes shows which fields agreed, which disagreed and how much each counted. Uncertain pairs wait for a person. When someone decides two records are never the same, that decision holds on every later run, and every golden record keeps the history of how it was formed.",
        ],
      },
    ],
  },
];

export const POSTS: readonly Post[] = [...ALL_POSTS].sort((a, b) => b.date.localeCompare(a.date));
