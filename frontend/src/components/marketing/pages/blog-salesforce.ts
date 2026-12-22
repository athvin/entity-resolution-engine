import type { Post } from "./blog-content";

/**
 * The Salesforce series: five posts for people searching for a way out of
 * duplicate records. Each targets its own search; the page that targets
 * "Salesforce duplicate management" itself is /solutions/roles/salesforce-admins,
 * which every one of them links to.
 *
 * Facts about Salesforce come from Salesforce Help, and facts about other
 * vendors from their own public pages, both read in December 2026 and linked
 * where they are used. Nothing here ranks a competitor or quotes a review.
 * What DupeZero does follows the rules in blog-content.ts, including its
 * limits: conversion is final, and undoing a merge does not move related
 * records back (er-server's lead_convert.rs and merge_restore.rs).
 */

const LANDING = "/solutions/roles/salesforce-admins";
const HELP = "https://help.salesforce.com/s/articleView?language=en_US&type=5&id=";
const RULES_HELP = `${HELP}sf.duplicate_rules_overview.htm`;
const JOBS_HELP = `${HELP}duplicate_jobs_considerations.htm`;
const MATCHING_HELP = `${HELP}sf.matching_rules_considerations.htm`;
const SHOW_HELP = `${HELP}sales.duplicates_existing_setup.htm`;
const CONTACT_MERGE_HELP = `${HELP}sales.contacts_merge_lex.htm`;
const ACCOUNT_MERGE_HELP = `${HELP}sales.account_merge_lex.htm`;
const CONTACT_CONSIDERATIONS = `${HELP}sf.contacts_considerations_for_merging_duplicates.htm`;
const ACCOUNT_CONSIDERATIONS = `${HELP}sf.account_merge_considerations.htm`;

export const SALESFORCE_POSTS: readonly Post[] = [
  {
    slug: "how-to-find-and-remove-duplicate-records-in-salesforce",
    title: "How to Find and Remove Duplicate Records in Salesforce",
    metaDescription:
      "How to find duplicate Leads, Contacts and Accounts in Salesforce, what the built-in tools can and cannot do, and how to remove duplicates without losing data.",
    summary:
      "If you need to get rid of duplicates in Salesforce, start by finding out how many you have, then remove them in an order that does not create new problems. Here is how, with the built-in tools first.",
    date: "2026-11-24",
    cta: { href: LANDING, label: "See how DupeZero works with Salesforce" },
    scene: {
      records: [
        {
          source: "Lead",
          name: "Priya Raman",
          label: "Email",
          value: "priya+events@oakfield.example",
        },
        { source: "Contact", name: "P. Raman", label: "Email", value: "priya@oakfield.example" },
        { source: "Contact", name: "Priya Raman", label: "Phone", value: "(415) 555-0118" },
      ],
      resolved: {
        entity: "E-3310",
        name: "Priya Raman",
        label: "Email",
        value: "priya@oakfield.example",
      },
      sentence:
        "Three records for one person: a plus tag, an initial and a missing email are enough to hide a duplicate. Illustrative records.",
    },
    sections: [
      {
        heading: "The short version",
        paragraphs: ["Removing duplicates safely comes down to six steps, in this order:"],
        points: [
          "Export a copy of the objects you are about to change.",
          "Measure the problem on a sample before you choose a tool.",
          "Turn on duplicate rules so that new duplicates slow down while you work.",
          "Find the duplicates already in the org, including Leads that match Contacts.",
          "Merge the clear matches, and have a person look at the unclear ones.",
          "Run the search again on a schedule, because duplicates come back.",
        ],
      },
      {
        heading: "Find out how many duplicates you have",
        paragraphs: [
          "You do not need software to get a first number. Build a report on Contacts grouped by email, and another on Accounts grouped by website, and look for groups with more than one row. That finds the exact copies.",
          "It will miss the rest: the contact entered once with a work email and once with a personal one, or the company recorded as both “Acme Inc.” and “Acme Incorporated”. To estimate those, take a few hundred records at random and check them by hand. The share you find is a better basis for planning than a guess about the whole org.",
        ],
      },
      {
        heading: "What Salesforce gives you",
        paragraphs: [
          "Salesforce has real duplicate management built in, and it is the right place to start.",
        ],
        subsections: [
          {
            heading: "Matching rules and duplicate rules",
            paragraphs: [
              "A matching rule says how two records are compared. A duplicate rule says what happens when they match: warn the user, block the save, or record it for a report. They run when someone creates or edits a record.",
              `There are limits to plan around. Salesforce allows [five active duplicate rules per object](${RULES_HELP}), each using up to three matching rules. The same page lists cases where duplicate rules do not run, including records made with Quick Create, records restored with Undelete, and Leads being converted when Apex Lead Convert is not enabled.`,
            ],
          },
          {
            heading: "Duplicate jobs",
            paragraphs: [
              `Duplicate jobs look through the records you already have. They are [available in Performance and Unlimited editions](${JOBS_HELP}), do not compare custom objects, and stop accepting new runs once completed jobs hold a million duplicates between them, until you delete some results.`,
            ],
          },
          {
            heading: "The merge screen",
            paragraphs: [
              `When a record page shows potential duplicates, you can [merge up to three records at a time](${CONTACT_MERGE_HELP}), choosing which record survives and which values to keep. If the page never mentions duplicates, an admin may need to [turn that on](${SHOW_HELP}). For a few dozen pairs this is all you need. Our guide to [merging Contacts and Accounts](/blog/how-to-merge-duplicate-contacts-and-accounts-in-salesforce) goes through it.`,
            ],
          },
        ],
      },
      {
        heading: "Where the built-in tools run out",
        paragraphs: [
          "Teams usually outgrow them for one of these reasons, not because the tools are bad:",
        ],
        points: [
          "There are thousands of duplicates, and merging three records at a time is not realistic.",
          "The org's edition does not include duplicate jobs, so there is no way to search the existing data.",
          "The same customers also live in a billing, support or marketing system that Salesforce rules cannot see.",
          "Someone needs to explain, later, why two customers were merged.",
        ],
      },
      {
        heading: "Remove duplicates without making a mess",
        paragraphs: [
          "Avoid deleting duplicates outright. Deleting a duplicate Contact can take its history with it, while merging moves related records to the one you keep. Merge first, and delete only records that are plainly junk.",
          "Work on Accounts before Contacts, so that Contacts end up under the right company. Then deal with [Leads that are already Contacts](/blog/leads-contacts-and-the-person-in-between), which need converting rather than merging. Before any large batch, check [what a bulk merge will trigger](/resources/preparing-for-a-bulk-merge) in your automations.",
        ],
      },
      {
        heading: "How DupeZero can help",
        paragraphs: [
          `[DupeZero](${LANDING}) connects to your org, pulls in the Leads, Contacts and Accounts you map, and compares them after [cleaning the values](/features/data-prep), so capitals, plus tags and nicknames do not hide a match. It can compare them with records from your other systems at the same time.`,
          "Each proposed match shows which fields agreed and which did not. You set the score above which pairs match on their own, and the band that waits for a person. Approved merges are previewed and then applied in Salesforce, with a journal that can restore the merged records. One limit to know: related records that moved in the merge, such as Opportunities, are not moved back by an undo.",
          "DupeZero does not block a duplicate at the moment someone types it in. Keep Salesforce's own duplicate rules switched on for that, and use scheduled runs to catch what gets past them.",
        ],
      },
      {
        heading: "Keep them from coming back",
        paragraphs: [
          "Duplicates are a flow, not a pile. Once the backlog is gone, find [where they come from](/resources/causes-of-salesforce-duplicates), fix the worst source, and look again every month. If the monthly number is falling, it is working.",
        ],
      },
    ],
  },
  {
    slug: "how-to-merge-duplicate-contacts-and-accounts-in-salesforce",
    title: "How to Merge Duplicate Contacts and Accounts in Salesforce",
    metaDescription:
      "Step by step: merge duplicate Contacts and Accounts in Salesforce Lightning, what happens to fields and related records, and how to handle thousands of merges.",
    summary:
      "Merging in Salesforce takes a minute. Choosing the right record to keep, and knowing what happens to everything attached to it, is the part worth slowing down for.",
    date: "2026-11-27",
    cta: { href: LANDING, label: "Merge at scale with DupeZero" },
    sections: [
      {
        heading: "Before you merge anything",
        paragraphs: ["Three checks prevent most regrets:"],
        points: [
          "Confirm it really is the same customer. A shared phone number can mean a household or a front desk.",
          "Pick the principal record on purpose. It is usually the one other systems refer to by ID, not simply the newest.",
          "Export the records first, so that you have the values that did not survive.",
        ],
      },
      {
        heading: "How to merge duplicate Contacts",
        paragraphs: [
          `In Lightning Experience, following [Salesforce's own instructions](${CONTACT_MERGE_HELP}):`,
        ],
        points: [
          "Open the Contact. If Salesforce has found potential duplicates, the page says so and offers to show them.",
          "Choose up to three Contacts to merge.",
          "Choose the principal Contact, then the value to keep for each field that differs.",
          "Check the summary and confirm.",
        ],
        subsections: [
          {
            heading: "What to watch for",
            paragraphs: [
              `Salesforce lists [considerations for merging Contacts](${CONTACT_CONSIDERATIONS}). The ones that catch people out: hidden and read-only fields always come from the principal record, whatever you chose for the visible ones, and the merged record keeps the oldest Created Date.`,
            ],
          },
        ],
      },
      {
        heading: "How to merge duplicate Accounts",
        paragraphs: [
          `The steps for [merging Accounts](${ACCOUNT_MERGE_HELP}) are the same, with the same limit of three at a time. The consequences are larger, because more hangs off an Account: Contacts, Opportunities, Cases and often a hierarchy.`,
          `Read the [considerations for Accounts](${ACCOUNT_CONSIDERATIONS}) first. For example, Accounts that belong to relationship groups cannot be merged in Lightning.`,
        ],
        points: [
          "Two Accounts with one name may be two sites you bill separately. Check the address and the owner before the name.",
          "Merge parent Accounts before their children.",
          "Merge Accounts before Contacts. Duplicate Contacts are easier to judge once they sit under one company.",
        ],
      },
      {
        heading: "When the duplicate is a Lead",
        paragraphs: [
          "A Lead and a Contact are different objects, so they are not merged with each other. You convert the Lead into the Contact that already exists. Conversion is final, so be sure of the match first. There is more on this in [Leads, Contacts and the person in between](/blog/leads-contacts-and-the-person-in-between).",
        ],
      },
      {
        heading: "Which values should survive?",
        paragraphs: [
          "By hand, you decide field by field. For more than a handful of merges, write the decision down as rules, or two people will make different choices:",
        ],
        points: [
          "Email: the most recently confirmed one, not the most recently edited record's.",
          "Phone and address: prefer the system that uses them. Billing usually has the best address.",
          "Owner: decide with sales before you start. This is the field people argue about.",
          "Consent and opt-out: keep the most restrictive value. Never let a merge opt someone back in.",
        ],
      },
      {
        heading: "What to do with thousands of merges",
        paragraphs: [
          "At three records a time, five thousand duplicates is weeks of clicking, and tired people make bad merges. Larger volumes need two things the merge screen does not have: rules that choose the surviving values, and a way to separate the obvious pairs from the doubtful ones.",
          "Go in batches. Merge a small one, check the results in Salesforce with someone who knows the accounts, and only then increase the size.",
        ],
        subsections: [
          {
            heading: "How DupeZero handles it",
            paragraphs: [
              `For [bulk Salesforce deduplication](${LANDING}), DupeZero groups duplicate Leads, Contacts and Accounts from your org, shows the [evidence for every match](/features/review), and builds [one golden record](/features/golden-records) from rules you choose for each field. Every merge is previewed before it is applied, and only the fields you allow are ever changed. If a record was edited in Salesforce after the preview was made, that merge is skipped rather than overwriting the edit.`,
              "Applied merges are kept in a journal. An undo restores the merged records and the changed fields, but it does not move related records, such as Opportunities or Cases, back to where they were. That is why the preview comes first.",
            ],
          },
        ],
      },
    ],
  },
  {
    slug: "salesforce-duplicate-rules-vs-deduplication-software",
    title: "Salesforce Duplicate Rules vs. Dedicated Deduplication Software",
    seoTitle: "Salesforce Duplicate Rules vs Deduplication Software",
    metaDescription:
      "What Salesforce duplicate rules and duplicate jobs do well, where they stop, and how to tell whether you need dedicated Salesforce deduplication software.",
    summary:
      "Salesforce's own duplicate rules are free, useful and enough for many orgs. Here is what they do, where they stop, and how to tell which side of the line you are on.",
    date: "2026-12-04",
    cta: { href: LANDING, label: "See DupeZero for Salesforce" },
    sections: [
      {
        heading: "They do different jobs",
        paragraphs: [
          "Duplicate rules are a check at the door: someone saves a record, and Salesforce looks for one like it. Dedicated software is mostly a search of the whole house: it looks through everything already there, groups what belongs together and helps you act on it.",
          "Most orgs with a serious duplicate problem need both. The question is whether you can stop at the first.",
        ],
      },
      {
        heading: "Side by side",
        paragraphs: [
          "The Salesforce column comes from Salesforce Help. The other describes what this kind of tool generally offers; products differ, so check each one.",
        ],
        table: {
          caption: "Salesforce's built-in tools and dedicated deduplication software",
          columns: ["What you need", "Built into Salesforce", "Dedicated software"],
          rows: [
            [
              "Warn or block at entry",
              `Yes, with duplicate rules. [Some ways of creating records skip them](${RULES_HELP}).`,
              "Some tools do. DupeZero does not.",
            ],
            [
              "Search existing records",
              `Duplicate jobs, in [Performance and Unlimited editions](${JOBS_HELP}).`,
              "Yes. This is the main reason to buy one.",
            ],
            [
              "Fuzzy matching",
              `Yes, for some fields. Fuzzy methods support [Latin characters only](${MATCHING_HELP}).`,
              "Yes, usually with more methods and more control.",
            ],
            [
              "Merging",
              `By hand, [up to three records at a time](${CONTACT_MERGE_HELP}).`,
              "In bulk, using rules for which values survive.",
            ],
            ["Records outside Salesforce", "No.", "Varies. DupeZero compares them together."],
            ["Cost", "Included with Salesforce.", "A separate subscription."],
          ],
        },
      },
      {
        heading: "What duplicate rules do well",
        paragraphs: [
          "They work at the moment a duplicate is created, which is the cheapest time to stop one. They run inside the page your reps already use, there is nothing to buy, and the standard rules are a sensible start.",
          `You can have [five active duplicate rules per object](${RULES_HELP}), which covers most needs if each rule has a clear purpose.`,
        ],
        points: [
          "Alert first, block later. Watch what a rule catches for a few weeks before you let it stop a save.",
          "Compare Leads with Contacts as well as with other Leads. That is where many duplicates hide.",
          "Test your integrations. An API user can behave differently from a person clicking Save.",
        ],
      },
      {
        heading: "Signs that you have outgrown them",
        paragraphs: ["If two or more of these are true, dedicated software is worth a look:"],
        points: [
          "You have a backlog that nobody will ever merge by hand.",
          "The same customers exist in other systems, and those copies disagree with Salesforce.",
          "Reviewers keep being asked about pairs that they already decided.",
          "You cannot say why two records were merged last year.",
          "You need one agreed version of each customer, not only fewer copies.",
        ],
      },
      {
        heading: "When you do not need software",
        paragraphs: [
          "If you have a few hundred duplicates and one main way in for new records, turn on the standard rules, spend a week merging by hand and look again next quarter. A tool will not help much if the real problem is a web form that creates a new Lead every time.",
        ],
      },
      {
        heading: "Questions to ask any vendor, including us",
        paragraphs: [
          "Whichever tools you compare, the answers to these separate them quickly. Our [comparison of Salesforce duplicate management tools](/blog/best-salesforce-duplicate-management-tools) goes through several by name.",
        ],
        points: [
          "Can I see why two records matched, field by field?",
          "What exactly does undo restore, and what does it leave behind?",
          "Where is my data processed, inside my org or outside it?",
          "Will it remember that two records are not duplicates?",
          "What does the price depend on: records, users or something else?",
        ],
      },
      {
        heading: "How DupeZero fits beside duplicate rules",
        paragraphs: [
          `DupeZero does not replace entry-time rules, and we suggest that you keep them on. It handles the rest of [Salesforce duplicate management](${LANDING}): finding duplicates across Leads, Contacts, Accounts and your other systems, putting the close calls [in front of a person](/features/review), and applying approved merges.`,
          "A decision that two records are not the same holds on every later run, and pricing depends only on your total number of records.",
        ],
      },
    ],
  },
  {
    slug: "how-to-clean-salesforce-data-before-a-crm-migration",
    title: "How to Clean Salesforce Data Before a CRM Migration",
    metaDescription:
      "A practical plan for Salesforce data cleansing before a migration: what to archive, how to standardize and deduplicate, and how to map old record IDs to new ones.",
    summary:
      "A migration copies your problems at full speed. Cleaning first is slower than you would like and much cheaper than cleaning afterwards. Here is an order of work that holds up.",
    date: "2026-12-15",
    cta: { href: "/contact", label: "Talk through your migration" },
    sections: [
      {
        heading: "Why duplicates hurt more during a migration",
        paragraphs: [
          "In a settled org, a duplicate is a nuisance. In a migration it breaks things. Related records attach to whichever copy loads first. Integrations that look customers up by email find two. Reports that should prove the move worked do not add up, and nobody can tell whether the migration or the data is to blame.",
          "It is worse when two orgs become one, because each has its own version of the same customers and neither is simply right.",
        ],
      },
      {
        heading: "An order of work",
        paragraphs: [
          "Each step makes the next one smaller, so the order matters more than the tools.",
        ],
        subsections: [
          {
            heading: "1. Decide what is not coming",
            paragraphs: [
              "The quickest record to clean is one you leave behind. Agree a rule with the business, such as no activity in three years and no open Opportunity, then archive what it catches. Check your retention obligations before you delete anything.",
            ],
          },
          {
            heading: "2. Profile every field",
            paragraphs: [
              "For each field you plan to move, look at how often it is filled in, how many different values it holds, and which values mean nothing: “N/A”, “test”, “000-000-0000”. Fields that are mostly empty may not need to exist in the new system at all.",
            ],
          },
          {
            heading: "3. Standardize the values",
            paragraphs: [
              "Put phone numbers in one format, states and countries in one list, and emails in lower case. Do this before looking for duplicates, because many of them only become visible once the formatting matches.",
            ],
          },
          {
            heading: "4. Resolve the duplicates",
            paragraphs: [
              "Accounts first, then Contacts, then Leads against Contacts. Match across every system that is feeding the migration, not within each one, or you will load clean lists that duplicate each other.",
            ],
          },
          {
            heading: "5. Build the crosswalk",
            paragraphs: [
              "For every record that was merged, keep a list of the old IDs and the one that replaced them. This is the step teams skip and then miss. Without it, you cannot attach historic Opportunities, invoices or support tickets to the right customer.",
            ],
          },
          {
            heading: "6. Rehearse",
            paragraphs: [
              "Load a slice into a sandbox and ask the people who know those customers to look them up. Compare counts before and after, and explain every difference. Then set a date after which the old system is read-only.",
            ],
          },
        ],
      },
      {
        heading: "Merge before the move, or during it?",
        paragraphs: [
          "Merging in the old org first is simplest when that org is healthy and its users can check the results. Resolving on the way across is better when several systems are combining, because no single org holds the whole picture.",
          "Either way, avoid leaving it until afterwards. By then people have started working in the new records, and every merge disturbs someone.",
        ],
      },
      {
        heading: "How entity resolution helps",
        paragraphs: [
          "Entity resolution means working out which records, in any system, describe the same person or company. It suits a migration because it does not ask which system is right. It groups the records first, then builds one version from the best values in each.",
          "In DupeZero, records arrive from Salesforce, through the API or as CSV files. You can [profile and clean each column](/features/data-prep), set [how fields are compared](/features/matching), review the uncertain pairs, and produce a [golden record](/features/golden-records) for each customer.",
          `Every golden record keeps the list of source records behind it, which gives you the crosswalk. Results can be written back to Salesforce or taken out by CSV download, up to 10,000 records in each file, and by API. There is more on [Salesforce data cleansing with DupeZero](${LANDING}).`,
        ],
      },
      {
        heading: "Pre-migration checklist",
        paragraphs: ["Before the final load, you should be able to say yes to all of these:"],
        points: [
          "A full export of the old system exists, and someone has opened it to check.",
          "The rule for what stays behind is written down and signed off.",
          "Every field in scope has an owner, a format and a source that wins.",
          "Duplicates have been resolved across all sources together.",
          "Merged IDs are recorded in a crosswalk.",
          "Opt-outs survived every merge.",
          "Duplicate rules are ready to switch on in the new org from the first day.",
        ],
      },
    ],
  },
  {
    slug: "best-salesforce-duplicate-management-tools",
    title: "Best Salesforce Duplicate Management Tools in 2027",
    metaDescription:
      "A balanced comparison of Salesforce duplicate management tools: native rules, Cloudingo, DemandTools, Plauti, DataGroomr, Insycle and DupeZero, by who each suits.",
    summary:
      "There is no single best tool, only a best fit for your data, your team and where the duplicates come from. We make one of these, so read this with that in mind. We have said where the others suit you better.",
    date: "2026-12-18",
    cta: { href: "/contact", label: "Ask whether DupeZero fits" },
    sections: [
      {
        heading: "How we put this together",
        paragraphs: [
          "DupeZero is our product, so this is not an independent review. We have not run these products against each other, and we do not score or rank them. What we say about other vendors comes from their own public pages and documentation, read in December 2026 and linked below. Products change, so confirm anything that matters to you with the vendor.",
        ],
      },
      {
        heading: "The short list",
        paragraphs: ["Start with the row that sounds most like your situation."],
        table: {
          caption: "Salesforce duplicate management tools, by what each is suited to",
          columns: ["Tool", "Worth a look if", "Check first"],
          rows: [
            [
              "Salesforce's own rules",
              "You mainly need to stop new duplicates, and the backlog is small.",
              "Whether your edition includes duplicate jobs.",
            ],
            [
              "Cloudingo",
              "You want an established Salesforce tool with scheduled and automated merges.",
              "Which licence includes undo and real-time merge.",
            ],
            [
              "DemandTools",
              "You do a lot of bulk data work, and deduplication is one part of it.",
              "Which edition has the modules you need.",
            ],
            [
              "Plauti Deduplicate",
              "Data must not leave Salesforce, or you need custom objects.",
              "Which objects can be merged and restored.",
            ],
            [
              "DataGroomr",
              "You want machine learning to do the matching without writing many rules.",
              "Which plan has cross-object matching and undo.",
            ],
            [
              "Insycle",
              "You run HubSpot or another CRM beside Salesforce.",
              "Which modules your plan includes.",
            ],
            [
              "DupeZero",
              "Customers are spread over several systems, and matches must be explained.",
              "The limits listed below.",
            ],
          ],
        },
      },
      {
        heading: "The tools, one at a time",
        paragraphs: ["What each vendor says it does, and who that is likely to suit."],
        subsections: [
          {
            heading: "Salesforce duplicate rules and jobs",
            paragraphs: [
              `Included with Salesforce. Duplicate rules warn or block as records are saved, and [duplicate jobs](${JOBS_HELP}) search existing records in Performance and Unlimited editions. Try these before paying for anything. We compare them with paid tools in [duplicate rules vs. dedicated software](/blog/salesforce-duplicate-rules-vs-deduplication-software).`,
            ],
          },
          {
            heading: "Cloudingo",
            paragraphs: [
              "A cloud tool built around Salesforce. Its [feature pages](https://cloudingo.com/features/dedupe/) describe manual, bulk and automated merging for Leads, Contacts, Accounts, Person Accounts and custom objects, on a schedule if you want one, and an import tool that checks a file for duplicates. It also offers [undo for merges](https://cloudingo.com/features/undo/) on its Professional and Enterprise plans.",
            ],
          },
          {
            heading: "DemandTools, from Validity",
            paragraphs: [
              "A long-standing toolkit for Salesforce admins. [Validity describes](https://www.validity.com/demandtools/) cleaning up existing duplicates, keeping new ones out and moving records in and out of Salesforce. Deduplication sits beside other bulk data tools, which suits admins who spend much of the week on data maintenance.",
            ],
          },
          {
            heading: "Plauti Deduplicate",
            paragraphs: [
              "An app that runs [entirely inside your Salesforce org](https://www.plauti.com/platform/salesforce/deduplicate), so records are not sent to another service. It covers standard and custom objects, and its [cross-object feature](https://www.plauti.com/hub/docs/salesforce/plauti-deduplicate/77setup-guide/cross-object) compares records of different types. Plauti says merging is available where Salesforce supports it for that object, and that many merges can be reversed. If your security team will not allow customer data to leave Salesforce, start here.",
            ],
          },
          {
            heading: "DataGroomr",
            paragraphs: [
              "A Salesforce tool that matches with machine learning models or with rules. Its [plans page](https://datagroomr.com/pricing/) lists duplicate checks as records are created or updated, with cross-object matching and merge undo on higher plans. Its price calculator is based mainly on the number of records you load.",
            ],
          },
          {
            heading: "Insycle",
            paragraphs: [
              "A data management tool for several CRMs. Its [plans page](https://www.insycle.com/pricing/) lists Salesforce, HubSpot, Pipedrive and others, bulk merging with a preview, and pricing based on the total records in your connected databases. It is a natural candidate when Salesforce is only one of your CRMs.",
            ],
          },
          {
            heading: "DupeZero",
            paragraphs: [
              `Ours. DupeZero is an entity resolution platform, not a Salesforce-only utility: it brings Leads, Contacts and Accounts together with records from your other systems, and resolves them into one [golden record](/features/golden-records) for each person or company. [How it works with Salesforce](${LANDING}) has the detail.`,
            ],
            points: [
              "Every match shows its evidence, field by field, including what disagreed.",
              "Uncertain pairs wait for a person. AI can recommend or decide within limits you set, and it is off by default.",
              "A decision that two records are not the same holds on every later run.",
              "Pricing depends only on total records, with no charge for connectors or users.",
            ],
          },
        ],
      },
      {
        heading: "When DupeZero is the wrong choice",
        paragraphs: ["We would rather you found these here than in a trial:"],
        points: [
          "You need duplicates blocked while someone types. DupeZero works after records are saved.",
          "Your data may not leave Salesforce. DupeZero processes records outside your org.",
          "You need to deduplicate custom objects, Cases or Opportunities. DupeZero resolves people and companies.",
          "You require a vendor with a security certification. We do not hold one today, as our [security page](/security) explains.",
          "You need related records moved back when a merge is undone. Our undo restores the merged records and fields only.",
        ],
      },
      {
        heading: "How to choose in two weeks",
        paragraphs: ["Feature lists look alike. Your own data does not, so use it:"],
        points: [
          "Take a thousand records from a sandbox that you know contain duplicates, and mark the true ones by hand.",
          "Give the same records to two or three tools.",
          "Count two things: the duplicates each one missed, and the pairs it matched wrongly. The second matters more.",
          "Ask the person who will use it every week to review twenty uncertain pairs in each.",
          "Undo a merge, then check what came back.",
          "Get the price in writing for your record count now, and for twice as many.",
        ],
      },
    ],
  },
];
