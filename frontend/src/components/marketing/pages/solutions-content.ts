/**
 * The Solutions pages: one per role and one per industry, rendered by
 * `app/(marketing)/solutions/{roles,industries}/[slug]`.
 *
 * Every "how it helps" line names a capability marked VERIFIED in
 * tests/verified-features.ts, and links to the page that describes it. How data
 * reaches DupeZero (the Salesforce app on AppExchange and API connections to
 * other systems) is owner-confirmed, 2026-11-20. Writing results back is
 * claimed for Salesforce only (owner decision, 2026-12-02, #1519): every other
 * system takes them by export and signed webhook. The
 * "where duplicates hurt" lines describe the visitor's situation, not the
 * product, and carry no statistics: none were supplied. Industry pages make no
 * compliance claim; each says so, and where regulated data is likely
 * (healthcare, financial services, education) the page asks the visitor to get
 * written confirmation before sending it.
 *
 * Slugs must match the paths in MARKETING_PATHS (src/lib/site/routes.ts);
 * tests/component/solutions-pages.test.tsx checks both directions.
 */

import type { ArticleSection } from "./resources-content";

export interface Help {
  title: string;
  body: string;
  href: string;
}

/** One record as one system holds it: illustrative, a person or a company. */
export interface SceneRecord {
  source: string;
  name: string;
  label: string;
  value: string;
}

/**
 * The page's resolution scene (#1263): three systems' versions of one person
 * or company, and the one record they resolve into. People and companies
 * only, with `.example` domains and 555 numbers: never a patient, a student,
 * an account number or anything sensitive, which solutions-pages.test.tsx
 * scans for.
 */
export interface ResolutionScene {
  records: readonly [SceneRecord, SceneRecord, SceneRecord];
  resolved: { entity: string; name: string; label: string; value: string };
  /** The arrow between them; "3 records → 1" unless a page says otherwise. */
  arrow?: string;
  sentence: string;
}

export interface Solution {
  slug: string;
  /** Menu label, and the eyebrow on the page. */
  name: string;
  title: string;
  lead: string;
  metaDescription: string;
  /** The search title, where the menu label says too little. */
  seoTitle?: string;
  /** Longer copy after "How DupeZero helps", and further reading at the end. */
  detail?: readonly ArticleSection[];
  reading?: readonly { href: string; label: string }[];
  hurts: readonly string[];
  helps: readonly Help[];
  useCases: readonly { title: string; body: string }[];
  note: { title: string; body: string };
  scene: ResolutionScene;
}

const MATCHING = "/features/matching";
const REVIEW = "/features/review";
const GOLDEN = "/features/golden-records";
const SECURITY = "/security";
const INTEGRATIONS = "/integrations";

export const CONNECT_NOTE = {
  title: "How your data reaches DupeZero",
  body: "Connect your Salesforce org with the DupeZero app on the Salesforce AppExchange, or connect other systems through their APIs. DupeZero pulls the records in, resolves the duplicates, and writes the clean records back into Salesforce; other systems take them by CSV export and signed webhook. A CSV upload works too, for a one-off list.",
};

const NO_CERTIFICATION =
  "DupeZero holds no security or industry compliance certification today, and this page does not imply one. Send DupeZero only the fields it needs for matching.";

const BEFORE_CONNECTING = "Before you connect your data";

export const ROLES: readonly Solution[] = [
  {
    slug: "salesforce-admins",
    name: "Salesforce admins",
    title: "Salesforce Duplicate Management: Find, Review, and Resolve Duplicate Records",
    lead: "You own the org's data quality, and every merge you approve is one you may have to defend. DupeZero finds duplicate Leads, Contacts and Accounts, and shows the evidence behind each match before anything is merged.",
    seoTitle: "Salesforce Duplicate Management Software",
    metaDescription:
      "Find duplicate Leads, Contacts and Accounts in Salesforce, review the evidence for each match, and merge them with a preview and an approval. Book a demo.",
    hurts: [
      "Entry-time duplicate rules miss the records that were already there, and the ones that only look alike.",
      "A bulk merge is hard to take back, so every uncertain pair has to be checked first.",
      "The same person sits in the org as both a Lead and a Contact.",
      "Imports and integrations keep adding records that already exist.",
    ],
    helps: [
      {
        title: "Rules you can read",
        body: "Choose which fields to compare and how strictly, and set fields that must agree before two records can match.",
        href: MATCHING,
      },
      {
        title: "Evidence before a merge",
        body: "Each proposed match shows which fields agreed, which disagreed, and how much each counted.",
        href: REVIEW,
      },
      {
        title: "Decisions that stick",
        body: "Record that two records are never the same, and that rule holds on every later run.",
        href: REVIEW,
      },
    ],
    useCases: [
      {
        title: "Find Leads that are already Contacts",
        body: "Bring in Leads and Contacts from your connected org as two sources in one people dataset, and see where they overlap.",
      },
      {
        title: "Check an import before it lands",
        body: "Upload a new list beside the records already pulled from your org to see which rows already exist.",
      },
      {
        title: "Plan a cleanup before a migration",
        body: "Resolve the duplicates in DupeZero first, review the close calls with the evidence in hand, and DupeZero writes the clean records back to your org.",
      },
    ],
    detail: [
      {
        heading: "Why Salesforce's own duplicate rules may not be enough",
        paragraphs: [
          "Salesforce's duplicate rules are worth switching on, and DupeZero is not a replacement for them. They check a record as it is saved. They do less for the duplicates already in your org, and they cannot see the customer records in your other systems.",
        ],
        points: [
          "Duplicate jobs, which search existing records, are [limited to Performance and Unlimited editions](https://help.salesforce.com/s/articleView?language=en_US&type=5&id=duplicate_jobs_considerations.htm).",
          "Some records skip the rules altogether, such as those made with [Quick Create](https://help.salesforce.com/s/articleView?language=en_US&type=5&id=sf.duplicate_rules_overview.htm).",
          "The merge screen takes [three records at a time](https://help.salesforce.com/s/articleView?language=en_US&type=5&id=sales.contacts_merge_lex.htm).",
          "For a fuller comparison, read [duplicate rules vs. dedicated software](/blog/salesforce-duplicate-rules-vs-deduplication-software).",
        ],
      },
      {
        heading: "From duplicate records to one you can trust",
        paragraphs: ["The same path for every object, with a person in charge of the close calls."],
        subsections: [
          {
            heading: "Find duplicate Leads, Contacts and Accounts",
            paragraphs: [
              "Leads and Contacts go into a people dataset, so a Lead that is already a Contact shows up. Accounts go into a company dataset, matched on names and website domains. [Values are cleaned first](/features/data-prep), so capitals, plus tags and legal suffixes do not hide a match, and scheduled pulls keep looking as new records arrive.",
            ],
          },
          {
            heading: "Review the close calls",
            paragraphs: [
              "You set the score above which pairs match without review, and the band that [waits for a person](/features/review). Reviewers see which fields agreed and which did not. If you turn AI on, it can recommend an answer, or decide only the pairs it is sure about.",
            ],
          },
          {
            heading: "Build the golden record",
            paragraphs: [
              "Choose, field by field, [which value survives](/features/golden-records): the most recent, the most complete, or the one from the system you trust most. Every value can be traced to the record it came from.",
            ],
          },
          {
            heading: "Merge in Salesforce, with approval",
            paragraphs: [
              "Merges are previewed, approved and then applied in your org, and only the fields you allow are changed. If someone edits a record after the preview, that merge is skipped. A duplicate Lead can be converted into its existing Contact.",
              "Applied merges are kept in a journal and can be undone: the merged records come back, and changed fields are restored unless someone has edited them since. Related records that moved in the merge are not moved back, and a Lead conversion is final.",
            ],
          },
        ],
      },
      {
        heading: "Why admins choose this over a merge tool",
        paragraphs: [
          "A merge tool helps you combine records faster. DupeZero is an entity resolution platform: it works out who each record describes, in Salesforce and beyond it, and keeps the reasons.",
        ],
        points: [
          "Evidence, not only a score. Anyone can see later why two customers were joined.",
          "More than one system. Billing, support and marketing records are matched together with your org's.",
          "Decisions that last. Say once that two records are different, and no later run asks again.",
          "Priced by records. Connectors and users are included.",
          "DupeZero does not suit everyone. We say where other products fit better in our [comparison of Salesforce duplicate management tools](/blog/best-salesforce-duplicate-management-tools).",
        ],
      },
    ],
    reading: [
      {
        href: "/blog/how-to-find-and-remove-duplicate-records-in-salesforce",
        label: "How to find and remove duplicate records",
      },
      {
        href: "/blog/how-to-merge-duplicate-contacts-and-accounts-in-salesforce",
        label: "How to merge Contacts and Accounts",
      },
      {
        href: "/blog/how-to-clean-salesforce-data-before-a-crm-migration",
        label: "Cleaning data before a migration",
      },
      { href: "/resources/causes-of-salesforce-duplicates", label: "What causes duplicates" },
    ],
    note: CONNECT_NOTE,
    scene: {
      records: [
        {
          source: "Lead",
          name: "Dana Whitfield",
          label: "Email",
          value: "dana@harborline.example",
        },
        {
          source: "Contact",
          name: "D. Whitfield",
          label: "Email",
          value: "dana.whitfield@harborline.example",
        },
        { source: "Contact", name: "Dana Whitfield", label: "Phone", value: "(312) 555-0144" },
      ],
      resolved: {
        entity: "E-2104",
        name: "Dana Whitfield",
        label: "Email",
        value: "dana.whitfield@harborline.example",
      },
      sentence:
        "A Lead and two Contacts for one person resolve into one record, with the evidence for every match.",
    },
  },
  {
    slug: "revenue-operations",
    name: "Revenue operations",
    title: "One record per customer, so pipeline and ownership add up.",
    lead: "When one customer lives in several records, activity history splits, reps collide, and reports disagree. DupeZero brings those records together into one golden record per person or company.",
    metaDescription:
      "How revenue operations teams use DupeZero to resolve duplicate customers and accounts so ownership, activity history and reporting line up.",
    hurts: [
      "Two reps work the same person because each found a different record.",
      "A customer's calls and emails are split across records, so nobody sees the whole history.",
      "Reports count one company more than once.",
      "Routing sends a returning customer to the wrong owner.",
    ],
    helps: [
      {
        title: "Golden records",
        body: "One record per person or company, traceable to every source record behind it.",
        href: GOLDEN,
      },
      {
        title: "Company matching",
        body: "Company datasets compare names and website domains after tidying them, so small differences do not hide a duplicate.",
        href: MATCHING,
      },
      {
        title: "Which value wins",
        body: "Field rules decide the surviving phone number, address and other values: most recent, most complete, or from the source you trust.",
        href: GOLDEN,
      },
    ],
    useCases: [
      {
        title: "Deduplicate Accounts",
        body: "Pull Accounts from your connected org into a company dataset and review the groups before anyone merges them.",
      },
      {
        title: "Settle ownership questions",
        body: "Trace a golden record to its source records to see which owner held which record.",
      },
      {
        title: "Keep it clean over time",
        body: "After the first full run, later runs can process only the records that are new or changed in your connected systems.",
      },
    ],
    note: CONNECT_NOTE,
    scene: {
      records: [
        {
          source: "CRM account",
          name: "Harborline Logistics",
          label: "Website",
          value: "harborline.example",
        },
        {
          source: "Billing",
          name: "HARBORLINE LOGISTICS LLC",
          label: "Website",
          value: "www.harborline.example",
        },
        {
          source: "Marketing list",
          name: "Harborline",
          label: "Website",
          value: "www.harborline.example",
        },
      ],
      resolved: {
        entity: "E-2187",
        name: "Harborline Logistics",
        label: "Website",
        value: "harborline.example",
      },
      sentence:
        "One account in the CRM, billing and the marketing list becomes one account, so reports count it once.",
    },
  },
  {
    slug: "marketing",
    name: "Marketing",
    title: "Reach each person once, and see everything they did.",
    lead: "Duplicates send the same email twice and split one person's engagement across records. DupeZero finds them, even when the email has capitals or a plus tag and the name is a nickname.",
    metaDescription:
      "How marketing teams use DupeZero to find duplicate contacts across lists and campaigns, so each person is reached once.",
    hurts: [
      "The same person receives a campaign twice, from two records.",
      "Engagement is split across records, so scoring sees less than happened.",
      "Event and list imports add people who are already in the database.",
      "Segments count people more than once.",
    ],
    helps: [
      {
        title: "Emails cleaned before comparing",
        body: "Capitals, plus tags and placeholder addresses are handled before records are compared.",
        href: MATCHING,
      },
      {
        title: "Nicknames recognised",
        body: "Common nicknames are matched to full names, so Liz and Elizabeth at the same company can be found.",
        href: MATCHING,
      },
      {
        title: "A clean list out",
        body: "Download a filtered set of golden records as CSV, up to 10,000 per download.",
        href: INTEGRATIONS,
      },
    ],
    useCases: [
      {
        title: "Clean an event list",
        body: "Upload the attendee list beside the contacts already in DupeZero and see who is new and who is already there.",
      },
      {
        title: "Deduplicate before a send",
        body: "Resolve the audience into golden records first, then build the send list from them.",
      },
      {
        title: "Bring one person's history together",
        body: "See every source record behind a person in one place.",
      },
    ],
    note: CONNECT_NOTE,
    scene: {
      records: [
        {
          source: "Webinar list",
          name: "Priya Raman",
          label: "Email",
          value: "priya.raman@northgate.example",
        },
        {
          source: "Newsletter",
          name: "P. Raman",
          label: "Email",
          value: "praman+news@northgate.example",
        },
        {
          source: "CRM contact",
          name: "Priya Raman",
          label: "Company",
          value: "Northgate Analytics",
        },
      ],
      resolved: {
        entity: "E-2230",
        name: "Priya Raman",
        label: "Email",
        value: "priya.raman@northgate.example",
      },
      sentence: "One person on three lists becomes one contact, so a campaign reaches her once.",
    },
  },
  {
    slug: "it-and-security",
    name: "IT and Security",
    title: "Know where customer data goes, and who can touch it.",
    lead: "Before a team connects your Salesforce org or other systems to anything, you need to know how the records are kept apart, protected and audited. Here is what DupeZero does today, and what it does not.",
    metaDescription:
      "For IT and security teams: how DupeZero separates, encrypts and audits customer records, how access works, and what it does not yet offer.",
    hurts: [
      "Teams want to clean data with tools that have not been reviewed.",
      "Customer records copied into another service need clear boundaries.",
      "Access has to follow least privilege, and actions have to be traceable.",
    ],
    helps: [
      {
        title: "Separate and encrypted",
        body: "Each customer's records are stored in a separate database and storage location, encrypted in transit and at rest.",
        href: SECURITY,
      },
      {
        title: "Roles and an audit log",
        body: "Viewer, steward and admin roles, and an audit log of actions kept for at least 400 days.",
        href: SECURITY,
      },
      {
        title: "AI only if you allow it",
        body: "AI features are off until your organisation turns them on, and can use your own provider key.",
        href: SECURITY,
      },
    ],
    useCases: [
      {
        title: "Review before a team signs up",
        body: "Start from the security page, then send us your questionnaire.",
      },
      {
        title: "Limit what leaves Salesforce",
        body: "DupeZero reads the objects and fields you map, and writes back only changes someone approved, each recorded in a journal. Agree that list before a team connects your org.",
      },
      {
        title: "Check outgoing calls",
        body: "Webhook calls are signed, so your systems can confirm they came from DupeZero.",
      },
    ],
    note: {
      title: "Sign-in options",
      body: "Sign in with a password or, where enabled, a verified Google account. Ask about your security requirements before connecting data.",
    },
    scene: {
      records: [
        {
          source: "ERP vendor",
          name: "Brightwell Systems",
          label: "Website",
          value: "brightwell.example",
        },
        {
          source: "Procurement",
          name: "BRIGHTWELL SYSTEMS INC.",
          label: "Website",
          value: "www.Brightwell.example",
        },
        { source: "CRM account", name: "Brightwell", label: "Phone", value: "(415) 555-0170" },
      ],
      resolved: {
        entity: "E-2312",
        name: "Brightwell Systems",
        label: "Website",
        value: "brightwell.example",
      },
      sentence:
        "One vendor in three systems resolves into one record, and every value says which system it came from.",
    },
  },
];

export const INDUSTRIES: readonly Solution[] = [
  {
    slug: "technology",
    name: "Technology",
    title: "Duplicates from sign-ups, trials and integrations, resolved.",
    lead: "Technology companies collect records from product sign-ups, trials, events and connected tools, often for the same person under different emails. DupeZero brings them together with the evidence shown.",
    metaDescription:
      "How technology companies use DupeZero to resolve duplicate leads, contacts and accounts from sign-ups, trials and integrations.",
    hurts: [
      "One person signs up with a work email and later with a personal one.",
      "Several people from one company arrive as separate, unconnected companies.",
      "Connected tools sync records that already exist.",
    ],
    helps: [
      {
        title: "Company matching on domains",
        body: "Website domains are tidied before comparing, so variants of one company can be grouped.",
        href: MATCHING,
      },
      {
        title: "Configurable comparisons",
        body: "Compare whole emails, or just the part before or after the @.",
        href: MATCHING,
      },
      {
        title: "Review the close calls",
        body: "Uncertain pairs go to a person with the evidence for and against.",
        href: REVIEW,
      },
    ],
    useCases: [
      {
        title: "Connect sign-ups to existing accounts",
        body: "Bring sign-ups in beside your Salesforce Accounts and see which companies you already know.",
      },
      {
        title: "Clean a trial list",
        body: "Find trial users who are already contacts before routing them.",
      },
    ],
    note: { title: BEFORE_CONNECTING, body: NO_CERTIFICATION },
    scene: {
      records: [
        {
          source: "Product signups",
          name: "lumencloud",
          label: "Website",
          value: "LumenCloud.example",
        },
        {
          source: "CRM account",
          name: "Lumen Cloud",
          label: "Website",
          value: "lumencloud.example",
        },
        {
          source: "Billing",
          name: "LUMEN CLOUD INC.",
          label: "Website",
          value: "www.lumencloud.example",
        },
      ],
      resolved: {
        entity: "E-2405",
        name: "Lumen Cloud",
        label: "Website",
        value: "lumencloud.example",
      },
      sentence:
        "Signups, the CRM and billing each hold the same customer. Resolved, it is one account.",
    },
  },
  {
    slug: "nonprofit",
    name: "Nonprofit",
    title: "One record for each supporter, however they gave.",
    lead: "Supporters give online, at events and by mail, and each channel can create its own record. DupeZero finds the records that describe the same person, so one supporter's giving is not split.",
    metaDescription:
      "How nonprofits use DupeZero to find duplicate supporter records created by different giving channels and events.",
    hurts: [
      "A supporter who gives through two channels appears as two people.",
      "Mailings reach the same person twice.",
      "Event and volunteer sign-ups add records that already exist.",
    ],
    helps: [
      {
        title: "Nicknames and formatting",
        body: "Names, emails, phone numbers and addresses are tidied before comparing, and common nicknames are recognised.",
        href: MATCHING,
      },
      {
        title: "Which value wins",
        body: "Choose the most recent address, or the one from the source you trust most.",
        href: GOLDEN,
      },
      {
        title: "Undo a wrong match",
        body: "Split records apart again if two supporters were joined by mistake. The history is kept.",
        href: REVIEW,
      },
    ],
    useCases: [
      {
        title: "Combine giving channels",
        body: "Bring each giving channel in as a source in one people dataset, and resolve them together.",
      },
      {
        title: "Clean before a mailing",
        body: "Resolve the mailing list into golden records first.",
      },
    ],
    note: { title: BEFORE_CONNECTING, body: NO_CERTIFICATION },
    scene: {
      records: [
        {
          source: "Donations",
          name: "Marcus Bell",
          label: "Email",
          value: "marcus.bell@mail.example",
        },
        { source: "Event sign-ups", name: "Marc Bell", label: "Phone", value: "(617) 555-0123" },
        { source: "Mailing list", name: "M. Bell", label: "Address", value: "12 Elm Row" },
      ],
      resolved: {
        entity: "E-2461",
        name: "Marcus Bell",
        label: "Email",
        value: "marcus.bell@mail.example",
      },
      sentence:
        "A donor who gives online, comes to events and reads the newsletter is one supporter, not three.",
    },
  },
  {
    slug: "financial-services",
    name: "Financial Services",
    title: "Know when two client records are the same client.",
    lead: "Clients, prospects and the companies they work for arrive through advisers, referrals and campaigns. DupeZero finds the duplicates and shows why, so a person decides the cases that matter.",
    metaDescription:
      "How financial services firms use DupeZero to find duplicate client, prospect and company records, with evidence for every match.",
    hurts: [
      "The same client is held by two advisers under slightly different names.",
      "A prospect list duplicates existing clients.",
      "Company records multiply under abbreviations and legal suffixes.",
    ],
    helps: [
      {
        title: "Rules no score can override",
        body: "Require fields to agree before two records can match, or rule a pair out whatever else agrees.",
        href: MATCHING,
      },
      {
        title: "People decide the close calls",
        body: "Set the threshold for automatic matches and send everything uncertain to review.",
        href: REVIEW,
      },
      {
        title: "A trail for every decision",
        body: "Every golden record keeps its history, and admins see an audit log of actions.",
        href: GOLDEN,
      },
    ],
    useCases: [
      {
        title: "Check a prospect list against clients",
        body: "Upload the list beside the clients pulled from your org and see who you already serve.",
      },
      {
        title: "Tidy company records",
        body: "Ignore legal suffixes when comparing company names.",
      },
    ],
    note: {
      title: BEFORE_CONNECTING,
      body: `${NO_CERTIFICATION} Tell us which client fields you plan to send before you connect, and we will confirm in writing whether we can hold them.`,
    },
    scene: {
      records: [
        {
          source: "CRM account",
          name: "Ostrander & Kail",
          label: "Website",
          value: "ostranderkail.example",
        },
        {
          source: "Onboarding sheet",
          name: "OSTRANDER AND KAIL LLP",
          label: "Phone",
          value: "(212) 555-0161",
        },
        {
          source: "Billing",
          name: "Ostrander Kail",
          label: "Website",
          value: "www.ostranderkail.example",
        },
      ],
      resolved: {
        entity: "E-2518",
        name: "Ostrander & Kail",
        label: "Website",
        value: "ostranderkail.example",
      },
      sentence:
        "One client company in three systems resolves into one record you can trace field by field.",
    },
  },
  {
    slug: "healthcare-and-life-sciences",
    name: "Healthcare & Life Sciences",
    title: "Duplicate contact and account records, resolved with care.",
    lead: "Provider, partner and customer contacts gather from many sources and drift apart. DupeZero finds the duplicates among people and organisations and shows the evidence for each match.",
    metaDescription:
      "How healthcare and life sciences teams use DupeZero to find duplicate contact and organisation records, with the limits on data stated plainly.",
    hurts: [
      "The same practitioner or contact appears under different spellings.",
      "Organisation records multiply across regions and teams.",
      "Lists from events and partners duplicate existing contacts.",
    ],
    helps: [
      {
        title: "Spelling and typos",
        body: "Compare names by similar spelling or a set number of typos.",
        href: MATCHING,
      },
      {
        title: "Review before merging",
        body: "Uncertain pairs wait for a person, with the evidence beside them.",
        href: REVIEW,
      },
      {
        title: "Keep the source in view",
        body: "Trace every golden record to the source records behind it.",
        href: GOLDEN,
      },
    ],
    useCases: [
      {
        title: "Clean a contact list",
        body: "Bring in contacts from several teams' systems and resolve them together.",
      },
      {
        title: "Tidy organisation records",
        body: "Group organisation records in a company dataset and review them before merging.",
      },
    ],
    note: {
      title: BEFORE_CONNECTING,
      body: `${NO_CERTIFICATION} Do not send patient health information to DupeZero until we have confirmed in writing that we can hold it.`,
    },
    scene: {
      records: [
        {
          source: "Supplier list",
          name: "Calder Medical Supply",
          label: "Website",
          value: "calder.example",
        },
        {
          source: "ERP vendor",
          name: "CALDER MEDICAL SUPPLY CO",
          label: "Website",
          value: "Calder.example",
        },
        { source: "CRM account", name: "Calder Medical", label: "Phone", value: "(608) 555-0119" },
      ],
      resolved: {
        entity: "E-2577",
        name: "Calder Medical Supply",
        label: "Website",
        value: "calder.example",
      },
      sentence: "A supplier listed three ways resolves into one company record.",
    },
  },
  {
    slug: "education",
    name: "Education",
    title: "One record for each student, applicant and alum.",
    lead: "People move from enquiry to applicant to student to alum, and each stage can leave its own record. DupeZero finds the records that describe the same person.",
    metaDescription:
      "How education institutions use DupeZero to find duplicate enquiry, applicant, student and alumni records.",
    hurts: [
      "An enquirer applies under a different email and becomes a second record.",
      "Alumni records drift from the student records they came from.",
      "Event and fair lists duplicate existing enquiries.",
    ],
    helps: [
      {
        title: "Dates and nicknames",
        body: "Compare dates of birth, including day and month swapped, and recognise common nicknames.",
        href: MATCHING,
      },
      {
        title: "Which value wins",
        body: "Keep the most recent email and address, or the one from the source you trust.",
        href: GOLDEN,
      },
      {
        title: "Review the close calls",
        body: "Uncertain pairs go to a person with the evidence for and against.",
        href: REVIEW,
      },
    ],
    useCases: [
      {
        title: "Join enquiries to applications",
        body: "Bring both systems in as sources in one people dataset and resolve them together.",
      },
      {
        title: "Clean an alumni list before an appeal",
        body: "Resolve the list into golden records before it is used.",
      },
    ],
    note: {
      title: BEFORE_CONNECTING,
      body: `${NO_CERTIFICATION} Tell us which student fields you plan to send before you connect, and we will confirm in writing whether we can hold them.`,
    },
    scene: {
      records: [
        {
          source: "Partners list",
          name: "Westbrook Foundation",
          label: "Website",
          value: "westbrook.example",
        },
        {
          source: "Events",
          name: "The Westbrook Foundation",
          label: "Website",
          value: "www.westbrook.example",
        },
        { source: "Grants sheet", name: "WESTBROOK FDN", label: "Phone", value: "(503) 555-0186" },
      ],
      resolved: {
        entity: "E-2630",
        name: "Westbrook Foundation",
        label: "Website",
        value: "westbrook.example",
      },
      sentence: "A partner organisation known to three offices resolves into one record.",
    },
  },
  {
    slug: "real-estate",
    name: "Real Estate",
    title: "The same buyer, seller or agent, once.",
    lead: "Buyers, sellers and agents reach you through listings, portals, open houses and referrals. DupeZero finds the records that describe the same person or brokerage.",
    metaDescription:
      "How real estate teams use DupeZero to find duplicate buyer, seller, agent and brokerage records from listings, portals and events.",
    hurts: [
      "A buyer enquires through two portals and becomes two leads.",
      "Agents follow up on someone a colleague already works with.",
      "Brokerage records multiply under different names.",
    ],
    helps: [
      {
        title: "Phone numbers and addresses",
        body: "US and Canadian phone numbers are put in one format, and addresses are compared part by part.",
        href: MATCHING,
      },
      {
        title: "Company matching",
        body: "Group brokerage records by tidied names and website domains.",
        href: MATCHING,
      },
      {
        title: "One record to work from",
        body: "Golden records bring a person's records together, traceable to each source.",
        href: GOLDEN,
      },
    ],
    useCases: [
      {
        title: "Merge portal leads",
        body: "Bring each portal's leads in as a source and resolve them together.",
      },
      {
        title: "Clean an open-house list",
        body: "See who on the list is already in your database.",
      },
    ],
    note: { title: BEFORE_CONNECTING, body: NO_CERTIFICATION },
    scene: {
      records: [
        {
          source: "Listing inquiry",
          name: "Elena Ortiz",
          label: "Email",
          value: "elena.ortiz@mail.example",
        },
        { source: "Open house", name: "E. Ortiz", label: "Phone", value: "(305) 555-0192" },
        {
          source: "CRM contact",
          name: "Elena Ortiz",
          label: "Email",
          value: "elena.o@mail.example",
        },
      ],
      resolved: {
        entity: "E-2688",
        name: "Elena Ortiz",
        label: "Email",
        value: "elena.ortiz@mail.example",
      },
      sentence:
        "An inquiry, an open-house sign-in and a CRM contact for one client become one record.",
    },
  },
  {
    slug: "manufacturing",
    name: "Manufacturing",
    title: "Distributors, dealers and customers, each counted once.",
    lead: "Accounts reach you through distributors, dealers, trade shows and direct sales, often under different names for the same company. DupeZero finds the duplicates and shows the evidence.",
    metaDescription:
      "How manufacturers use DupeZero to find duplicate account and contact records from distributors, dealers, trade shows and direct sales.",
    hurts: [
      "One customer is recorded once by a dealer and again by direct sales.",
      "Company names vary by abbreviation and legal suffix.",
      "Trade show lists duplicate existing contacts.",
    ],
    helps: [
      {
        title: "Company matching",
        body: "Compare company names with legal suffixes ignored, and website domains after tidying.",
        href: MATCHING,
      },
      {
        title: "Places",
        body: "Compare addresses part by part, or two locations within a set distance.",
        href: MATCHING,
      },
      {
        title: "Review the close calls",
        body: "Uncertain pairs go to a person with the evidence for and against.",
        href: REVIEW,
      },
    ],
    useCases: [
      {
        title: "Deduplicate the account list",
        body: "Pull Accounts from your connected org into a company dataset and review the groups.",
      },
      {
        title: "Check a trade show list",
        body: "Upload the list beside the contacts already in DupeZero and see who is already there.",
      },
    ],
    note: { title: BEFORE_CONNECTING, body: NO_CERTIFICATION },
    scene: {
      records: [
        {
          source: "ERP supplier",
          name: "Kestrel Fasteners",
          label: "Website",
          value: "kestrel.example",
        },
        {
          source: "Purchasing",
          name: "KESTREL FASTENERS LTD",
          label: "Website",
          value: "www.Kestrel.example",
        },
        { source: "Quality list", name: "Kestrel", label: "Phone", value: "(414) 555-0137" },
      ],
      resolved: {
        entity: "E-2742",
        name: "Kestrel Fasteners",
        label: "Website",
        value: "kestrel.example",
      },
      sentence:
        "One supplier in the ERP, purchasing and the quality list resolves into one record.",
    },
  },
];

/** Use cases for the Solutions overview, each backed by a verified capability. */
export const USE_CASES: readonly { title: string; body: string; href: string }[] = [
  {
    title: "Find Leads that are already Contacts",
    body: "Two objects from your connected org, one people dataset: see where they overlap.",
    href: MATCHING,
  },
  {
    title: "Check a list before importing it",
    body: "Upload a new list beside the records already in DupeZero to see which rows already exist.",
    href: "/product#how-it-works",
  },
  {
    title: "Deduplicate Accounts",
    body: "Group company records by tidied names and domains, then review them.",
    href: MATCHING,
  },
  {
    title: "Clean up before a migration",
    body: "Resolve duplicates first, with the evidence, then decide what to merge.",
    href: REVIEW,
  },
  {
    title: "One clean record everywhere",
    body: "Resolved records go back into Salesforce and out to your other systems by export and webhook, so every team works from the same clean data.",
    href: GOLDEN,
  },
  {
    title: "Defend a decision later",
    body: "Every golden record keeps its history, and admins see an audit log.",
    href: SECURITY,
  },
];

export const ROLE_BASE = "/solutions/roles";
export const INDUSTRY_BASE = "/solutions/industries";

/** /solutions: one company, seen three ways by three teams, resolved once. */
export const SOLUTIONS_SCENE: ResolutionScene = {
  records: [
    {
      source: "Sales · CRM",
      name: "Meridian Supply",
      label: "Website",
      value: "meridiansupply.example",
    },
    {
      source: "Finance · billing",
      name: "MERIDIAN SUPPLY INC.",
      label: "Website",
      value: "www.MeridianSupply.example",
    },
    {
      source: "Support · helpdesk",
      name: "Meridian Supply Co",
      label: "Website",
      value: "meridian-supply.example",
    },
  ],
  resolved: {
    entity: "E-1042",
    name: "Meridian Supply",
    label: "Seen by",
    value: "Sales, finance and support",
  },
  sentence:
    "Sales, finance and support each see Meridian Supply their own way. Resolved once, every team works from the same record.",
};

/** /about: the name, explained by the job. */
export const ABOUT_SCENE: ResolutionScene = {
  records: [
    { source: "Salesforce", name: "Meridian Supply", label: "Kept", value: "the original" },
    { source: "CSV upload", name: "MERIDIAN SUPPLY INC.", label: "Found", value: "a duplicate" },
    { source: "API", name: "Meridian Supply Co", label: "Found", value: "a duplicate" },
  ],
  resolved: { entity: "E-1042", name: "Meridian Supply", label: "Dupes", value: "0" },
  arrow: "2 duplicates → 0",
  sentence:
    "The name is the job: take the duplicates down to zero, and keep one record for every company and person.",
};
