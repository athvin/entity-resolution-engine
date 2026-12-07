/**
 * /features/matching's mapping desk as data: the Accounts dataset, two files a
 * visitor can drop on it, and everything their choices lead to. Pure, so the
 * desk (mapping-desk.tsx) only draws and times it, and a unit test holds every
 * claim it makes to the product.
 *
 * Each rule here is one the product verifiably applies, and most are the
 * product's own code rather than a copy of it:
 * - **The attributes are the account type's own** (`ACCOUNT_CANONICAL_ATTRIBUTES`,
 *   labelled as the app labels them), and every one must be mapped before a
 *   source can be created, as the new-source wizard requires.
 * - **A dropped file starts where the wizard starts it**: its header hints
 *   (`suggestMapping`, `suggestIdColumn`) fill what they recognise. They
 *   recognise nothing in accounts.csv, and every attribute in contacts.csv.
 * - **An attribute takes one column, and a column feeds one attribute**, the
 *   shape of a source's `columns:` block and the rule the analysis enforces on
 *   the model's answer. A second column dropped on a taken attribute is caught
 *   and asked about; nothing is silently replaced.
 * - **"Analyse with AI" is the source analysis (#1614)**: it fills only what
 *   is still empty, never overwrites a choice already made, and leaves what it
 *   is unsure of. Its record key comes from the statistics alone, with the
 *   er-ai baseline's own reason (`sampleOf` is the product's profiler), so it
 *   stands whether or not AI is on. Its grain fit is the grain check below.
 *   The model is sent column names, fill rates and value shapes from
 *   `shapeOf`, never a value. The desk shows a reason and no confidence
 *   figure, as the wizard does for a mapped attribute.
 * - **The record id names one row.** Its verdict is the wizard's own
 *   `checkIntegrity` run over the file: a repeated or blank id blocks it,
 *   because a repeat overwrites a row with no error anywhere. Which rows are
 *   the same account is matching's job, not the id's.
 * - **The grain check (#1612) warns and never blocks.** It mirrors
 *   er-server's `grain_warnings` over the P015 rule in
 *   `er-profile/src/rules/grain.rs`: measured on the desk's mapping, as
 *   `config/validate` measures a draft against the latest delivery, and the
 *   person-column evidence alone when nothing measures. A unit test pins its
 *   constants and wording to that source.
 * - **Columns left unmapped are kept**, as the wizard says, not dropped.
 *
 * Both files are fictional. Meridian Supply's values come from the shared
 * scene model (meridian.ts), and it is an account, so neither file carries an
 * email; the other companies are the ones the home audit names.
 */
import { DEMO_DATASETS, GRAIN_LABEL } from "../demo/story-model";
import { ACCOUNT_GOLDEN_ATTRIBUTES } from "@/lib/domain/attributes";
import {
  ACCOUNT_CANONICAL_ATTRIBUTES,
  parseCsv,
  profileCsv,
  suggestIdColumn,
  suggestMapping,
  type ColumnProfile,
} from "@/lib/domain/csv-profile";
import { checkIntegrity, type Finding } from "@/lib/domain/integrity";
import { shapeOf } from "@/lib/schema-ai/redact";
import { sampleOf, type SampleColumn } from "@/lib/source-analysis/sample";
import { MERIDIAN_ENTITY, MERIDIAN_NAME, MERIDIAN_SOURCES } from "./meridian";

/* ── The dataset ─────────────────────────────────────────────────────────── */

const ACCOUNTS = DEMO_DATASETS[0];

/** Home 03's Accounts dataset: the promise the page opens on. */
export const DATASET = {
  name: ACCOUNTS.name,
  promise: ACCOUNTS.grainLine,
  holds: GRAIN_LABEL[ACCOUNTS.grain],
  /** The grain as er-profile names it: what one golden record stands for. */
  noun: "account",
} as const;

export type Attribute = (typeof ACCOUNT_CANONICAL_ATTRIBUTES)[number];

/** The canonical key's golden-record counterpart, where the two are spelled apart. */
const GOLDEN_KEY: Partial<Record<Attribute, string>> = { phone: "phone_e164" };

function labelOf(attribute: Attribute): string {
  const key = GOLDEN_KEY[attribute] ?? attribute;
  const golden = ACCOUNT_GOLDEN_ATTRIBUTES.find((descriptor) => descriptor.key === key);
  if (!golden) throw new Error(`no label for ${attribute}`);
  return golden.label;
}

/** What an account source is mapped onto, in the product's order and words. */
export const ATTRIBUTES: readonly { key: Attribute; label: string }[] =
  ACCOUNT_CANONICAL_ATTRIBUTES.map((key) => ({ key, label: labelOf(key) }));

export function attributeLabel(attribute: Attribute): string {
  return ATTRIBUTES.find((entry) => entry.key === attribute)?.label ?? attribute;
}

/** Where the record id goes: not an attribute, so no column is moved to fill it. */
export const RECORD_ID = "record_id" as const;
export type Target = Attribute | typeof RECORD_ID;

/* ── The files ───────────────────────────────────────────────────────────── */

export type FileKey = "accounts" | "contacts";
export type Column = string;
export type FileRow = { cells: Readonly<Record<string, string>>; entity: string };

/** One suggestion: an attribute, a column and one reason, the product's shape. */
export type Suggestion = { attribute: Attribute; column: Column; reason: string };

export type DeskFile = {
  key: FileKey;
  /** As uploaded. */
  name: string;
  /** The source's name, which the grain check's message quotes. */
  source: string;
  via: string;
  columns: readonly Column[];
  rows: readonly FileRow[];
  /** Whether each row is a person: what the fold's payoff says it merged. */
  people: boolean;
  /** How a row reads in the fold: its id, a name, and one more cell. */
  view: (row: FileRow) => { id: string; name: string; aside: string };
  /** What the model answers for this file's unmapped attributes. */
  answer: readonly Suggestion[];
};

const SALESFORCE = MERIDIAN_SOURCES[0];
const CSV = MERIDIAN_SOURCES[1];

/** The entities the other companies resolve to, as the home audit numbers them. */
const WRENFIELD_PEDIATRICS = "E-1187";
const WRENFIELD_DENTAL = "E-1190";
const FENNICK = "E-1312";

/** The name each account's golden record carries. */
export const ACCOUNT_NAMES: Readonly<Record<string, string>> = {
  [MERIDIAN_ENTITY]: MERIDIAN_NAME,
  [WRENFIELD_PEDIATRICS]: "Wrenfield Pediatrics",
  [WRENFIELD_DENTAL]: "Wrenfield Family Dental",
  [FENNICK]: "Fennick & Rowe Interiors",
};

/**
 * accounts.csv's header, as a CRM export spells it. None of these is a name
 * the wizard's header hints recognise, which is the file AI help exists for.
 */
const ACCOUNT_COLUMNS = [
  "Acct ID",
  "Acct Name",
  "DBA",
  "Web",
  "Ph#",
  "Addr1",
  "Locality",
  "St",
  "Post Cd",
  "Owner",
] as const;

/**
 * Eight rows, four accounts. Two Wrenfield practices share a building and a
 * front desk, and stay two accounts, as the home audit keeps them.
 */
const ACCOUNT_ROWS: readonly FileRow[] = [
  {
    entity: MERIDIAN_ENTITY,
    cells: {
      "Acct ID": "AC-0042",
      "Acct Name": SALESFORCE.raw.name,
      DBA: "",
      Web: "meridiansupply.example",
      "Ph#": SALESFORCE.raw.phone,
      Addr1: SALESFORCE.raw.address,
      Locality: "San Francisco",
      St: "CA",
      "Post Cd": "94107",
      Owner: "J. Ortiz",
    },
  },
  {
    entity: WRENFIELD_PEDIATRICS,
    cells: {
      "Acct ID": "AC-0115",
      "Acct Name": "Wrenfield Pediatrics",
      DBA: "",
      Web: "wrenfieldpeds.example",
      "Ph#": "(503) 555-0187",
      Addr1: "400 Alder Ave, Suite 2",
      Locality: "Portland",
      St: "OR",
      "Post Cd": "97205",
      Owner: "M. Chen",
    },
  },
  {
    entity: MERIDIAN_ENTITY,
    cells: {
      "Acct ID": "AC-0117",
      "Acct Name": CSV.raw.name,
      DBA: "Meridian",
      Web: "www.meridiansupply.example",
      "Ph#": CSV.raw.phone,
      Addr1: CSV.raw.address,
      Locality: "San Francisco",
      St: "CA",
      "Post Cd": "94107",
      Owner: "J. Ortiz",
    },
  },
  {
    entity: FENNICK,
    cells: {
      "Acct ID": "AC-0203",
      "Acct Name": "Fennick & Rowe Interiors",
      DBA: "Fennick & Rowe",
      Web: "fennickrowe.example",
      "Ph#": "(503) 555-0163",
      Addr1: "61 Pine St",
      Locality: "Portland",
      St: "OR",
      "Post Cd": "97204",
      Owner: "A. Okafor",
    },
  },
  {
    entity: WRENFIELD_DENTAL,
    cells: {
      "Acct ID": "AC-0291",
      "Acct Name": "Wrenfield Family Dental",
      DBA: "",
      Web: "wrenfielddental.example",
      "Ph#": "(503) 555-0187",
      Addr1: "400 Alder Ave, Suite 5",
      Locality: "Portland",
      St: "OR",
      "Post Cd": "97205",
      Owner: "M. Chen",
    },
  },
  {
    entity: MERIDIAN_ENTITY,
    cells: {
      "Acct ID": "AC-0388",
      "Acct Name": "Meridian Supply Inc",
      DBA: "",
      Web: "meridiansupply.example",
      "Ph#": "+1 415 555 0142",
      Addr1: "18 Mercer St",
      Locality: "SF",
      St: "CA",
      "Post Cd": "94107",
      Owner: "R. Vale",
    },
  },
  {
    entity: WRENFIELD_PEDIATRICS,
    cells: {
      "Acct ID": "AC-0415",
      "Acct Name": "Wrenfield Pediatrics",
      DBA: "",
      Web: "wrenfieldpeds.example",
      "Ph#": "503-555-0187",
      Addr1: "400 Alder Avenue, Ste 2",
      Locality: "Portland",
      St: "OR",
      "Post Cd": "97205",
      Owner: "M. Chen",
    },
  },
  {
    entity: FENNICK,
    cells: {
      "Acct ID": "AC-0433",
      "Acct Name": "Fennick and Rowe Interiors",
      DBA: "",
      Web: "www.fennickrowe.example",
      "Ph#": "503.555.0163",
      Addr1: "61 Pine Street",
      Locality: "Portland",
      St: "OR",
      "Post Cd": "97204",
      Owner: "A. Okafor",
    },
  },
];

/**
 * contacts.csv: the same CRM's contacts export, one row per person at the
 * same four companies, with the clean headers an export tool writes. The
 * wizard's hints map every attribute and its record id names each row once,
 * so nothing but the grain check stands between it and an account dataset.
 * No email column: Meridian Supply is an account, and its evidence never
 * rests on one.
 */
const CONTACT_COLUMNS = [
  "contact_id",
  "first_name",
  "last_name",
  "company",
  "website",
  "phone",
  "street",
  "city",
  "state",
  "zip",
] as const;

type Workplace = {
  entity: string;
  website: string;
  street: string;
  city: string;
  state: string;
  zip: string;
};

const WORKPLACES: Readonly<Record<string, Workplace>> = {
  [MERIDIAN_ENTITY]: {
    entity: MERIDIAN_ENTITY,
    website: SALESFORCE.raw.domain,
    street: SALESFORCE.raw.address,
    city: "San Francisco",
    state: "CA",
    zip: "94107",
  },
  [WRENFIELD_PEDIATRICS]: {
    entity: WRENFIELD_PEDIATRICS,
    website: "wrenfieldpeds.example",
    street: "400 Alder Ave, Suite 2",
    city: "Portland",
    state: "OR",
    zip: "97205",
  },
  [FENNICK]: {
    entity: FENNICK,
    website: "fennickrowe.example",
    street: "61 Pine St",
    city: "Portland",
    state: "OR",
    zip: "97204",
  },
  [WRENFIELD_DENTAL]: {
    entity: WRENFIELD_DENTAL,
    website: "wrenfielddental.example",
    street: "400 Alder Ave, Suite 5",
    city: "Portland",
    state: "OR",
    zip: "97205",
  },
};

/**
 * Twenty-four people: eight at Meridian Supply, six at Wrenfield Pediatrics,
 * five each at the other two. The first eight interleave the companies as
 * accounts.csv does, since those are the rows the fold shows. Direct lines in
 * the 555-01xx range kept for fiction; one Meridian row spells the website
 * with www, as a CRM field typed by hand does.
 */
const PEOPLE: readonly [string, string, string, string][] = [
  [MERIDIAN_ENTITY, "Dana", "Whitfield", "(415) 555-0151"],
  [WRENFIELD_PEDIATRICS, "Claire", "Novak", "(503) 555-0111"],
  [MERIDIAN_ENTITY, "Marcus", "Bell", "(415) 555-0152"],
  [FENNICK, "Elena", "Rossi", "(503) 555-0121"],
  [WRENFIELD_DENTAL, "Aaron", "Wolfe", "(503) 555-0131"],
  [MERIDIAN_ENTITY, "Priya", "Raman", "(415) 555-0153"],
  [WRENFIELD_PEDIATRICS, "Sam", "Adeyemi", "(503) 555-0112"],
  [FENNICK, "Ben", "Okoro", "(503) 555-0122"],
  [MERIDIAN_ENTITY, "Leo", "Fischer", "(415) 555-0154"],
  [WRENFIELD_DENTAL, "Maya", "Lund", "(503) 555-0132"],
  [WRENFIELD_PEDIATRICS, "Ines", "Moreau", "(503) 555-0113"],
  [MERIDIAN_ENTITY, "Hana", "Sato", "(415) 555-0155"],
  [FENNICK, "Tess", "Marlow", "(503) 555-0123"],
  [WRENFIELD_DENTAL, "Felix", "Brandt", "(503) 555-0133"],
  [MERIDIAN_ENTITY, "Owen", "Clarke", "(415) 555-0156"],
  [WRENFIELD_PEDIATRICS, "Paul", "Lindqvist", "(503) 555-0114"],
  [FENNICK, "Ivan", "Petrov", "(503) 555-0124"],
  [WRENFIELD_DENTAL, "Joy", "Mensah", "(503) 555-0134"],
  [MERIDIAN_ENTITY, "Rosa", "Delgado", "(415) 555-0157"],
  [WRENFIELD_PEDIATRICS, "Grace", "Kim", "(503) 555-0115"],
  [FENNICK, "Lucy", "Hart", "(503) 555-0125"],
  [WRENFIELD_DENTAL, "Ruth", "Kaplan", "(503) 555-0135"],
  [MERIDIAN_ENTITY, "Theo", "Grant", "(415) 555-0158"],
  [WRENFIELD_PEDIATRICS, "Victor", "Hale", "(503) 555-0116"],
];

const CONTACT_ROWS: readonly FileRow[] = PEOPLE.map(([entity, first, last, phone], index) => {
  const place = WORKPLACES[entity];
  if (!place) throw new Error(`no workplace for ${entity}`);
  return {
    entity,
    cells: {
      contact_id: `CT-${String(3001 + index)}`,
      first_name: first,
      last_name: last,
      company: ACCOUNT_NAMES[entity] ?? entity,
      // Leo Fischer's row carries the website as the CSV source spells it.
      website: index === 8 ? CSV.raw.domain : place.website,
      phone,
      street: place.street,
      city: place.city,
      state: place.state,
      zip: place.zip,
    },
  };
});

/**
 * What the model answers for accounts.csv: an attribute, a column and one
 * reason each. Illustrative wording, kept to what the model is shown (a name,
 * a fill rate, value shapes). `St` could be a street or a state, so it is left
 * for the person, as the prompt asks.
 */
function accountsAnswer(): Suggestion[] {
  return [
    {
      attribute: "company_name",
      column: "Acct Name",
      reason: "Acct means account, and every row has one.",
    },
    {
      attribute: "domain",
      column: "Web",
      reason: `Values shaped ${shapesOf("Web").join(" and ")}: web addresses.`,
    },
    {
      attribute: "phone",
      column: "Ph#",
      reason: `Shaped ${shapesOf("Ph#").join(" and ")}: phone numbers.`,
    },
    { attribute: "addr_street", column: "Addr1", reason: "A number, then words: a street line." },
    { attribute: "addr_city", column: "Locality", reason: "Locality means the town or city." },
    { attribute: "addr_postal", column: "Post Cd", reason: "Digits only; Cd is short for code." },
  ];
}

/** The reason er-ai's baseline gives a mapping its name hints found. */
export const NAME_HINT_REASON = "The column name matches the attribute.";

/** For a file whose headers the hints read, the analysis' mapping is theirs. */
function hintAnswer(columns: readonly Column[]): Suggestion[] {
  const hinted = suggestMapping([...columns], "account");
  return ATTRIBUTES.flatMap(({ key }) => {
    const column = hinted[key];
    return column ? [{ attribute: key, column, reason: NAME_HINT_REASON }] : [];
  });
}

export const FILES: Readonly<Record<FileKey, DeskFile>> = {
  accounts: {
    key: "accounts",
    name: "accounts.csv",
    source: "accounts",
    via: "CSV upload",
    columns: ACCOUNT_COLUMNS,
    rows: ACCOUNT_ROWS,
    people: false,
    view: (row) => ({
      id: row.cells["Acct ID"] ?? "",
      name: row.cells["Acct Name"] ?? "",
      aside: row.cells.Locality ?? "",
    }),
    get answer() {
      return ANSWERS.accounts;
    },
  },
  contacts: {
    key: "contacts",
    name: "contacts.csv",
    source: "contacts",
    via: "CSV upload",
    columns: CONTACT_COLUMNS,
    rows: CONTACT_ROWS,
    people: true,
    view: (row) => ({
      id: row.cells.contact_id ?? "",
      name: `${row.cells.first_name ?? ""} ${row.cells.last_name ?? ""}`,
      aside: row.cells.company ?? "",
    }),
    get answer() {
      return ANSWERS.contacts;
    },
  },
};

/** The file the visitor can drop instead of the one on the desk. */
export function otherFile(file: FileKey): FileKey {
  return file === "accounts" ? "contacts" : "accounts";
}

function csvCell(value: string): string {
  return /[",\n]/.test(value) ? `"${value.replaceAll('"', '""')}"` : value;
}

/** A file as it would be uploaded, so the product's own parser reads it. */
export function fileText(file: DeskFile): string {
  return [
    file.columns.map(csvCell).join(","),
    ...file.rows.map((row) =>
      file.columns.map((column) => csvCell(row.cells[column] ?? "")).join(","),
    ),
  ].join("\n");
}

type Derived = {
  parsed: string[][];
  profile: { columns: ColumnProfile[]; rowCount: number };
  sample: SampleColumn[];
};

const DERIVED = new Map<FileKey, Derived>();

/** Each file through the product's parser, the wizard's profiler and the analysis' sampler. */
function derived(key: FileKey): Derived {
  const cached = DERIVED.get(key);
  if (cached) return cached;
  const text = fileText(FILES[key]);
  const parsed = parseCsv(text);
  const [header = [], ...rows] = parsed;
  const made = { parsed, profile: profileCsv(text), sample: sampleOf(header, rows).columns };
  DERIVED.set(key, made);
  return made;
}

/** The file accounts.csv, kept under its old names for the desk's first moment. */
export const FILE = { name: FILES.accounts.name, via: FILES.accounts.via } as const;
export const COLUMNS = ACCOUNT_COLUMNS;
export const ROWS = ACCOUNT_ROWS;
export const FILE_TEXT = fileText(FILES.accounts);

/** A column's fill rate, through the wizard's own `profileCsv`. */
export function fillRate(column: Column, file: FileKey = "accounts"): number {
  return derived(file).profile.columns.find((entry) => entry.name === column)?.fillRate ?? 0;
}

/** The shapes AI is sent for a column, through the product's `shapeOf`. */
export function shapesOf(column: Column, file: FileKey = "accounts"): string[] {
  const samples =
    derived(file).profile.columns.find((entry) => entry.name === column)?.samples ?? [];
  return [...new Set(samples.map(shapeOf))].slice(0, 2);
}

const ANSWERS: Record<FileKey, readonly Suggestion[]> = {
  accounts: accountsAnswer(),
  contacts: hintAnswer(CONTACT_COLUMNS),
};

/** accounts.csv's answer, under its old name. */
export const AI_ANSWER = ANSWERS.accounts;

/** The column the person maps that AI left: the one a scripted run maps by hand. */
export const LEFT_FOR_YOU: Suggestion = { attribute: "addr_region", column: "St", reason: "" };

/** The decoy: a second name column a person might also drop on Company. */
export const DECOY: { column: Column; attribute: Attribute } = {
  column: "DBA",
  attribute: "company_name",
};

/* ── The record key, from the statistics (er-ai's `baseline`) ──────────────── */

/** er-ai's thresholds: a key is present on every row and unique. */
const KEY_FILL_MIN = 0.99;
const KEY_DISTINCT_MIN = 0.99;
const TIME_PARSE_MIN = 0.9;

/** er-ai's `key_like`: `id`, `crm_id`, `account_no`. */
function keyLike(name: string): boolean {
  const n = name.toLowerCase();
  return (
    n === "id" ||
    n === "key" ||
    n === "ref" ||
    ["_id", "_no", "_key", "_number", "id", "_uuid", "_guid", "_ref", "_num"].some((suffix) =>
      n.endsWith(suffix),
    )
  );
}

/** er-ai's `hint_matches` for the account attributes: a column read as data, not a name. */
function readsAsAttribute(name: string): boolean {
  const n = name.toLowerCase().replaceAll(/[ -]/g, "_");
  const any = (needles: string[]) => needles.some((needle) => n.includes(needle));
  return (
    any(["company", "organi", "org_name", "account_name", "business", "legal_name"]) ||
    any(["domain", "website", "web_site", "url", "homepage"]) ||
    any(["phone", "mobile", "tel"]) ||
    [
      "street_address",
      "address",
      "address_line",
      "address_line1",
      "address1",
      "addr_line",
      "street",
    ].includes(n) ||
    any(["city", "town"]) ||
    any(["region", "state", "province"]) ||
    any(["postal", "zip"])
  );
}

export type KeySuggestion = { column: Column; reason: string };

/**
 * The record key the statistics support, best first, as er-ai's `baseline`
 * ranks it: always present and unique, not read as an attribute or a time,
 * and named like an identifier or carrying digits the way codes do.
 */
export function keyCandidates(file: FileKey): KeySuggestion[] {
  return (
    derived(file)
      .sample.filter(
        (column) =>
          column.fill_rate >= KEY_FILL_MIN &&
          column.distinct_ratio !== null &&
          column.distinct_ratio >= KEY_DISTINCT_MIN,
      )
      .filter(
        (column) =>
          !readsAsAttribute(column.name) &&
          Math.max(column.parses_as_timestamp ?? 0, column.parses_as_date ?? 0) < TIME_PARSE_MIN,
      )
      .map((column) => ({ column, named: keyLike(column.name) }))
      .filter(({ column, named }) => named || column.shapes.some((shape) => shape.includes("9")))
      // Named first, then by name in byte order, as Rust's `cmp` sorts them.
      .sort(
        (a, b) =>
          Number(b.named) - Number(a.named) ||
          (a.column.name < b.column.name ? -1 : a.column.name > b.column.name ? 1 : 0),
      )
      .slice(0, 3)
      .map(({ column, named }) => ({
        column: column.name,
        reason: `Every row has a value and ${String(Math.round((column.distinct_ratio ?? 0) * 100))}% of them are distinct${
          named
            ? ", and the name reads like an identifier"
            : ", and its values carry digits the way codes do"
        }.`,
      }))
  );
}

/** The key the analysis proposes: its first candidate. */
export function keySuggestion(file: FileKey): KeySuggestion | null {
  return keyCandidates(file)[0] ?? null;
}

/* ── The grain check (er-profile P015, er-server `grain_warnings`) ─────────── */

/** er-profile's floor: below this many populated rows, repetition says nothing. */
export const MIN_GRAIN_ROWS = 20;
/** Rows per value at which repetition alone suggests the wrong grain. */
export const FINER_GRAIN_RATIO = 3.0;
/** Rows per value that is enough when person columns corroborate it. */
export const FINER_GRAIN_RATIO_WITH_EVIDENCE = 1.5;
/** What keys one account, strongest first: the columns whose repetition is measured. */
export const GRAIN_KEY_ATTRIBUTES = ["domain", "company_name"] as const;

/**
 * er-profile's `PERSON_COLUMNS`: names, normalized to lower-case
 * alphanumerics, that carry a person's attributes. Without email and phone,
 * which an accounts export carries as the company's own.
 */
export const PERSON_COLUMNS = [
  "firstname",
  "givenname",
  "fname",
  "forename",
  "lastname",
  "surname",
  "familyname",
  "lname",
  "middlename",
  "fullname",
  "contactname",
  "contactfirstname",
  "contactlastname",
  "salutation",
  "jobtitle",
  "title",
  "birthdate",
  "dateofbirth",
  "dob",
  "gender",
  "mobile",
  "mobilephone",
] as const;

function normalized(name: string): string {
  return name.replaceAll(/[^A-Za-z0-9]/g, "").toLowerCase();
}

/** The delivered columns that look like a finer grain: sorted, as a delivery lists them. */
export function finerGrainColumns(columns: readonly Column[]): Column[] {
  return [...columns]
    .sort((a, b) => (a < b ? -1 : a > b ? 1 : 0))
    .filter((column) => (PERSON_COLUMNS as readonly string[]).includes(normalized(column)));
}

/** One grain-identifying column, measured: trimmed and case-folded, blanks left out. */
export type GrainMeasure = {
  attribute: Attribute;
  column: Column;
  rows: number;
  distinct: number;
  ratio: number;
};

function measure(file: DeskFile, attribute: Attribute, column: Column): GrainMeasure | null {
  const values = file.rows
    .map((row) => (row.cells[column] ?? "").trim().toLowerCase())
    .filter((value) => value !== "");
  const distinct = new Set(values).size;
  if (distinct === 0) return null;
  return { attribute, column, rows: values.length, distinct, ratio: values.length / distinct };
}

export type GrainWarning = {
  code: "finer_grain" | "repeating_grain";
  /** The product's sentence, backticks and all. */
  message: string;
  /** The columns that show it: the repeating one first, then the person columns. */
  evidence: Column[];
  /** The repetition measured, when there was enough of the file to measure. */
  measured: GrainMeasure | null;
};

function nameList(names: readonly string[], limit: number): string {
  const shown = names.slice(0, limit).map((name) => `\`${name}\``);
  const rest = names.length - limit;
  return rest > 0 ? `${shown.join(", ")} and ${String(rest)} more` : shown.join(", ");
}

/**
 * Whether the file on the desk fits one golden record per account, as the
 * product says it. Measured on the desk's mapping when a grain column is
 * mapped and there are enough rows (P015's message, which names the
 * repeating column and the person columns); otherwise the person columns
 * alone, as source analysis says it for a file with nothing measured.
 */
export function grainWarning(state: DeskState): GrainWarning | null {
  const file = FILES[state.file];
  const evidence = finerGrainColumns(file.columns);
  const noun = DATASET.noun;
  const golden = `one golden record per ${noun}`;

  let worst: GrainMeasure | null = null;
  for (const attribute of GRAIN_KEY_ATTRIBUTES) {
    const column = state.mapping[attribute];
    if (!column) continue;
    const measured = measure(file, attribute, column);
    if (!measured || measured.rows < MIN_GRAIN_ROWS) continue;
    // Rust's `max_by` keeps the last of equals: so does `>=`.
    if (!worst || measured.ratio >= worst.ratio) worst = measured;
  }
  const threshold = evidence.length === 0 ? FINER_GRAIN_RATIO : FINER_GRAIN_RATIO_WITH_EVIDENCE;
  if (worst && worst.ratio >= threshold) {
    const measured = `\`${worst.column}\` (${worst.attribute}) repeats ${worst.ratio.toFixed(1)} rows per value (${String(worst.rows)} rows, ${String(worst.distinct)} distinct)`;
    const message =
      evidence.length === 0
        ? `Source \`${file.source}\` may not be one row per ${noun}: in its latest delivery ${measured}. If the export is one row per ${noun}, that is heavy duplication resolution will merge; if it is one row per contact, order or activity, it is finer than this dataset's grain (${golden}) — map a source with one row per ${noun}.`
        : `Source \`${file.source}\` looks finer than one row per ${noun}: ${measured}, and the delivery carries person columns ${nameList(evidence, 6)}. This dataset resolves to ${golden}, so these rows would merge people into their ${noun} — map an export with one row per ${noun}, or resolve these rows in a person dataset.`;
    const named = [worst.column, ...evidence];
    return {
      code: named.length > 1 ? "finer_grain" : "repeating_grain",
      message,
      evidence: named,
      measured: worst,
    };
  }
  if (evidence.length === 0) return null;
  return {
    code: "finer_grain",
    message: `This dataset resolves to ${golden}, but this source carries person columns (${evidence.map((column) => `\`${column}\``).join(", ")}): it may hold one row per contact, which would merge people into their ${noun}.`,
    evidence,
    measured: null,
  };
}

/**
 * What the check looked at, for a file it has nothing to say about: the
 * person columns, and whether the company name or domain could be measured.
 */
export function grainChecks(state: DeskState): string[] {
  const file = FILES[state.file];
  const people = finerGrainColumns(file.columns);
  const mapped = GRAIN_KEY_ATTRIBUTES.flatMap((attribute) => {
    const column = state.mapping[attribute];
    const measured = column ? measure(file, attribute, column) : null;
    return measured ? [measured] : [];
  });
  const worst = mapped.reduce<GrainMeasure | null>(
    (best, next) => (!best || next.ratio >= best.ratio ? next : best),
    null,
  );
  const repeat = !worst
    ? "Repetition is measured on the company name or domain, once one is mapped."
    : worst.rows < MIN_GRAIN_ROWS
      ? `Repetition takes ${String(MIN_GRAIN_ROWS)} rows to measure; ${file.name} has ${String(worst.rows)}.`
      : `\`${worst.column}\` repeats ${worst.ratio.toFixed(1)} rows per value: no more than duplicates do.`;
  return [
    people.length === 0
      ? "No person columns, such as a first name or a job title."
      : `Person columns: ${people.map((column) => `\`${column}\``).join(", ")}.`,
    repeat,
  ];
}

/* ── The accounts the rows fold into ─────────────────────────────────────── */

/** How many rows the fold draws: all of accounts.csv, the first of contacts.csv. */
export const SHOWN_ROWS = 8;

export function shownRows(file: FileKey): readonly FileRow[] {
  return FILES[file].rows.slice(0, SHOWN_ROWS);
}

export type Account = { entity: string; name: string; rows: readonly number[] };

function groupRows(rows: readonly FileRow[]): Account[] {
  return rows.reduce<Account[]>((groups, row, index) => {
    const group = groups.find((candidate) => candidate.entity === row.entity);
    if (group) group.rows = [...group.rows, index];
    else
      groups.push({
        entity: row.entity,
        name: ACCOUNT_NAMES[row.entity] ?? row.entity,
        rows: [index],
      });
    return groups;
  }, []);
}

/** Every row of a file grouped by the account it resolves to, in order of first appearance. */
export function accountsOf(file: FileKey): readonly Account[] {
  return groupRows(FILES[file].rows);
}

/** accounts.csv's accounts, under the old name. */
export const ACCOUNTS_FOLDED: readonly Account[] = accountsOf("accounts");

/** Where a shown row sits once folded: its account's slot, and its place in that stack. */
export function foldSlot(
  row: number,
  file: FileKey = "accounts",
): { group: number; member: number } {
  const groups = groupRows(shownRows(file));
  const group = groups.findIndex((account) => account.rows.includes(row));
  const member = groups[group]?.rows.indexOf(row) ?? 0;
  return { group, member };
}

export function plural(count: number, one: string, many = `${one}s`): string {
  return `${String(count)} ${count === 1 ? one : many}`;
}

/* ── State ────────────────────────────────────────────────────────────────── */

export type Conflict = { attribute: Attribute; column: Column };

/** What just happened, which the status line puts into words. */
export type Note =
  | { kind: "start" }
  | { kind: "dropped"; file: FileKey }
  | { kind: "idle" }
  | { kind: "picked"; column: Column }
  | { kind: "mapped"; column: Column; attribute: Attribute; from: Attribute | null }
  | { kind: "unmapped"; column: Column; attribute: Attribute }
  | { kind: "conflict" }
  | { kind: "kept"; conflict: Conflict; kept: Column }
  | { kind: "replaced"; conflict: Conflict; was: Column }
  | { kind: "asking" }
  | { kind: "keySuggested"; column: Column }
  | { kind: "suggested"; suggestion: Suggestion }
  | { kind: "answered"; filled: number; key: Column | null }
  | { kind: "recordId"; column: Column }
  | { kind: "recordIdCleared" }
  | { kind: "folded" };

export type DeskState = {
  /** The file on the desk. */
  file: FileKey;
  mapping: Readonly<Partial<Record<Attribute, Column>>>;
  /** AI's reason, on the attributes it filled that nobody has changed since. */
  reasons: Readonly<Partial<Record<Attribute, string>>>;
  recordId: Column | null;
  /** The statistics' reason, while the record id is the one the analysis proposed. */
  recordIdReason: string | null;
  /** A column picked up with a tap or the keyboard, waiting for a place. */
  picked: Column | null;
  /** A second column dropped on a taken attribute, waiting for the person. */
  conflict: Conflict | null;
  /** Whether AI has been asked, and whether its answer is in. */
  ai: "idle" | "asking" | "answered";
  /** How many attributes AI filled since it was last asked. */
  aiFilled: number;
  /** The record id the analysis filled since it was last asked. */
  aiKey: Column | null;
  folded: boolean;
  note: Note;
};

export type DeskAction =
  | { type: "file"; file: FileKey }
  | { type: "pick"; column: Column | null }
  | { type: "place"; column: Column; target: Target }
  | { type: "unmap"; attribute: Attribute }
  | { type: "clearRecordId" }
  | { type: "resolve"; use: "kept" | "dropped" }
  | { type: "ask" }
  | { type: "suggestKey"; key: KeySuggestion }
  | { type: "suggest"; suggestion: Suggestion }
  | { type: "answered" }
  | { type: "fold" }
  | { type: "reset" };

/** A file as the wizard opens it: whatever its header hints recognise, filled. */
export function startFor(file: FileKey): DeskState {
  const columns = [...FILES[file].columns];
  return {
    file,
    mapping: suggestMapping(columns, "account"),
    reasons: {},
    recordId: suggestIdColumn(columns),
    recordIdReason: null,
    picked: null,
    conflict: null,
    ai: "idle",
    aiFilled: 0,
    aiKey: null,
    folded: false,
    note: { kind: "start" },
  };
}

export const DESK_START: DeskState = startFor("accounts");

/** The attribute a column feeds, if any. */
export function attributeOf(state: DeskState, column: Column): Attribute | null {
  for (const { key } of ATTRIBUTES) if (state.mapping[key] === column) return key;
  return null;
}

export function unmappedAttributes(state: DeskState): Attribute[] {
  return ATTRIBUTES.filter(({ key }) => !state.mapping[key]).map(({ key }) => key);
}

/** Columns that feed nothing and do not name the row: kept, not dropped. */
export function keptColumns(state: DeskState): Column[] {
  return FILES[state.file].columns.filter(
    (column) => !attributeOf(state, column) && column !== state.recordId,
  );
}

/**
 * What AI would suggest now: its answer, less anything already settled in
 * either direction, which is the rule the analysis applies to the model.
 */
export function aiQueue(state: DeskState): Suggestion[] {
  const taken = new Set(Object.values(state.mapping));
  return FILES[state.file].answer.filter(
    (suggestion) => !state.mapping[suggestion.attribute] && !taken.has(suggestion.column),
  );
}

/** The record key the analysis would fill now: only into an empty slot. */
export function aiKey(state: DeskState): KeySuggestion | null {
  return state.recordId === null ? keySuggestion(state.file) : null;
}

/**
 * "Analyse with AI" is offered on every file, as the wizard offers it: besides
 * the mapping it proposes the record key and checks the grain.
 */
export function canAsk(state: DeskState): boolean {
  return state.ai !== "asking";
}

/** The record id's verdict: the wizard's `checkIntegrity` over the file on the desk. */
export function recordIdFinding(column: Column, file: FileKey = "accounts"): Finding | null {
  const { parsed, profile } = derived(file);
  const [header = [], ...rows] = parsed;
  const findings = checkIntegrity({
    columns: profile.columns,
    rowCount: profile.rowCount,
    idColumn: column,
    mapping: {},
    rows,
    header,
  });
  return (
    findings.find((finding) => finding.severity === "block" && finding.column === column) ?? null
  );
}

/** Everything still standing between the visitor and the run, in their words. */
export function missing(state: DeskState): string[] {
  const out: string[] = [];
  const unmapped = unmappedAttributes(state);
  if (unmapped.length > 0) out.push(`map ${unmapped.map(attributeLabel).join(", ")}`);
  if (state.conflict) out.push(`settle ${attributeLabel(state.conflict.attribute)}`);
  if (state.recordId === null) out.push("choose the record id");
  else if (recordIdFinding(state.recordId, state.file))
    out.push("choose a record id that does not repeat");
  return out;
}

/** Ready to run. The grain check warns and never stands in the way. */
export function ready(state: DeskState): boolean {
  return missing(state).length === 0;
}

function withoutColumn(
  mapping: DeskState["mapping"],
  column: Column,
): Partial<Record<Attribute, Column>> {
  const next: Partial<Record<Attribute, Column>> = {};
  for (const { key } of ATTRIBUTES) {
    const mapped = mapping[key];
    if (mapped && mapped !== column) next[key] = mapped;
  }
  return next;
}

function withoutReason(
  reasons: DeskState["reasons"],
  ...attributes: (Attribute | null)[]
): Partial<Record<Attribute, string>> {
  return Object.fromEntries(
    Object.entries(reasons).filter(([key]) => !attributes.includes(key as Attribute)),
  );
}

/** Put a column on an attribute, moving it if it fed another one. */
function map(state: DeskState, column: Column, attribute: Attribute): DeskState {
  const from = attributeOf(state, column);
  const mapping = { ...withoutColumn(state.mapping, column), [attribute]: column };
  return {
    ...state,
    mapping,
    reasons: withoutReason(state.reasons, from, attribute),
    conflict: null,
    picked: null,
    folded: false,
    note: { kind: "mapped", column, attribute, from: from === attribute ? null : from },
  };
}

export function reduceDesk(state: DeskState, action: DeskAction): DeskState {
  switch (action.type) {
    case "file":
      // A new file is a new source: it opens as the wizard opens it.
      return { ...startFor(action.file), note: { kind: "dropped", file: action.file } };

    case "pick":
      if (action.column === null) return { ...state, picked: null, note: { kind: "idle" } };
      if (!FILES[state.file].columns.includes(action.column)) return state;
      return {
        ...state,
        picked: action.column,
        conflict: null,
        note: { kind: "picked", column: action.column },
      };

    case "place": {
      const { column, target } = action;
      if (!FILES[state.file].columns.includes(column)) return state;
      if (target === RECORD_ID) {
        return {
          ...state,
          recordId: column,
          recordIdReason: null,
          picked: null,
          conflict: null,
          folded: false,
          note: { kind: "recordId", column },
        };
      }
      const holder = state.mapping[target];
      if (holder === column) return { ...state, picked: null, conflict: null };
      // Two columns for one attribute is caught, never silently replaced.
      if (holder) {
        return {
          ...state,
          picked: null,
          conflict: { attribute: target, column },
          folded: false,
          note: { kind: "conflict" },
        };
      }
      return map(state, column, target);
    }

    case "unmap": {
      const column = state.mapping[action.attribute];
      if (!column) return state;
      return {
        ...state,
        mapping: withoutColumn(state.mapping, column),
        reasons: withoutReason(state.reasons, action.attribute),
        conflict: null,
        folded: false,
        note: { kind: "unmapped", column, attribute: action.attribute },
      };
    }

    case "clearRecordId":
      return {
        ...state,
        recordId: null,
        recordIdReason: null,
        folded: false,
        note: { kind: "recordIdCleared" },
      };

    case "resolve": {
      const { conflict } = state;
      if (!conflict) return state;
      const holder = state.mapping[conflict.attribute];
      if (!holder) return { ...state, conflict: null };
      if (action.use === "kept") {
        return { ...state, conflict: null, note: { kind: "kept", conflict, kept: holder } };
      }
      const next = map(state, conflict.column, conflict.attribute);
      return { ...next, note: { kind: "replaced", conflict, was: holder } };
    }

    case "ask":
      if (!canAsk(state)) return state;
      return {
        ...state,
        ai: "asking",
        aiFilled: 0,
        aiKey: null,
        picked: null,
        conflict: null,
        note: { kind: "asking" },
      };

    case "suggestKey": {
      // Never over a person's choice, and only the key the statistics support.
      if (state.ai !== "asking" || state.recordId !== null) return state;
      const proposed = keySuggestion(state.file);
      if (proposed?.column !== action.key.column) return state;
      return {
        ...state,
        recordId: proposed.column,
        recordIdReason: proposed.reason,
        aiKey: proposed.column,
        folded: false,
        note: { kind: "keySuggested", column: proposed.column },
      };
    }

    case "suggest": {
      const { suggestion } = action;
      // Never over a person's choice: one made while the answer was on its way wins.
      if (state.ai !== "asking") return state;
      if (!aiQueue(state).some((queued) => queued.attribute === suggestion.attribute)) return state;
      if (!FILES[state.file].answer.includes(suggestion)) return state;
      return {
        ...state,
        mapping: { ...state.mapping, [suggestion.attribute]: suggestion.column },
        reasons: { ...state.reasons, [suggestion.attribute]: suggestion.reason },
        aiFilled: state.aiFilled + 1,
        folded: false,
        note: { kind: "suggested", suggestion },
      };
    }

    case "answered": {
      if (state.ai !== "asking") return state;
      return {
        ...state,
        ai: "answered",
        note: { kind: "answered", filled: state.aiFilled, key: state.aiKey },
      };
    }

    case "fold":
      if (!ready(state)) return state;
      return { ...state, folded: true, picked: null, note: { kind: "folded" } };

    case "reset":
      return DESK_START;
  }
}

/* ── Words ────────────────────────────────────────────────────────────────── */

/** The record id's line in its slot: the check's outcome, in the desk's words. */
export function recordIdLine(column: Column, file: FileKey = "accounts"): string {
  const rows = FILES[file].rows.length;
  const finding = recordIdFinding(column, file);
  if (!finding) return `${plural(rows, "row")}, ${plural(rows, "id")}: each row named once.`;
  if (finding.message.includes("empty"))
    return `Empty on ${plural(finding.rows ?? 0, "row")}: a row without an id cannot be addressed.`;
  return `Repeats on ${plural(finding.rows ?? 0, "row")}: a later row would overwrite an earlier one.`;
}

/** The grain check's verdict, in one clause the status line can carry. */
function grainClause(state: DeskState): string {
  return grainWarning(state)
    ? `The grain check warns that ${FILES[state.file].name} looks finer than one row per ${DATASET.noun}.`
    : "No grain warning.";
}

/** The status line: what just happened, then what is left. Announced politely. */
export function statusOf(state: DeskState): string {
  const { note } = state;
  const file = FILES[state.file];
  const left = missing(state);
  const warned = grainWarning(state) !== null;
  const readyLine = warned
    ? " Ready: find the accounts, though the grain check warns."
    : " Ready: find the accounts.";
  const next = left.length > 0 ? ` Still to do: ${left.join("; ")}.` : readyLine;
  switch (note.kind) {
    case "start":
      return "Drag a column onto an attribute, or select one and then the other. Or ask AI.";
    case "dropped": {
      if (!warned) return `${file.name} is on the desk.${next}`;
      const hinted = unmappedAttributes(state).length === 0 && state.recordId !== null;
      const opening = hinted
        ? `${file.name} dropped on ${DATASET.name}: its headers map every attribute and ${state.recordId ?? ""} names each row once.`
        : `${file.name} dropped on ${DATASET.name}.`;
      return `${opening} ${grainClause(state)}`;
    }
    case "idle":
      return `Nothing picked up.${next}`;
    case "picked":
      return `${note.column} picked up. Choose where it goes, or press Escape.`;
    case "mapped":
      return note.from
        ? `${note.column} moved from ${attributeLabel(note.from)} to ${attributeLabel(note.attribute)}.${next}`
        : `${note.column} → ${attributeLabel(note.attribute)}.${next}`;
    case "unmapped":
      return `${note.column} no longer feeds ${attributeLabel(note.attribute)}.${next}`;
    case "conflict": {
      const conflict = state.conflict;
      if (!conflict) return next.trim();
      const holder = state.mapping[conflict.attribute] ?? "";
      return `Caught: ${attributeLabel(conflict.attribute)} already takes ${holder}, and an attribute takes one column. Keep ${holder}, or use ${conflict.column} instead?`;
    }
    case "kept":
      return `${attributeLabel(note.conflict.attribute)} keeps ${note.kept}; ${note.conflict.column} stays with the record, unmapped.${next}`;
    case "replaced":
      return `${attributeLabel(note.conflict.attribute)} now takes ${note.conflict.column} instead of ${note.was}.${next}`;
    case "asking":
      return `Analysing ${file.name}. The model sees column names, fill rates and value shapes, never a value.`;
    case "keySuggested":
      return `Suggested: ${note.column} as the record id.`;
    case "suggested":
      return `AI suggests ${note.suggestion.column} → ${attributeLabel(note.suggestion.attribute)}.`;
    case "answered": {
      const unsure = unmappedAttributes(state).map(attributeLabel);
      const key = note.key ? ` and suggested ${note.key} as the record id` : "";
      const filled =
        note.filled === 0 && !note.key
          ? "AI had nothing to add."
          : note.filled === 0
            ? `AI suggested ${note.key ?? ""} as the record id: check it before you go on.`
            : `AI filled ${String(note.filled)}${key}: check each before you go on.`;
      const leftOver = unsure.length > 0 ? ` It left ${unsure.join(", ")} for you.` : "";
      return `${filled}${leftOver} ${grainClause(state)}${left.length > 0 ? next : readyLine}`;
    }
    case "recordId": {
      const finding = recordIdFinding(note.column, state.file);
      return finding
        ? `Caught: ${note.column} cannot be the record id. ${recordIdLine(note.column, state.file)} Rows that are the same account are matching's job, not the id's.`
        : `${note.column} names each row.${next}`;
    }
    case "recordIdCleared":
      return `No record id.${next}`;
    case "folded": {
      const accounts = accountsOf(state.file);
      const rows = file.rows.length;
      if (file.people)
        return `${plural(rows, "row")}, ${plural(accounts.length, "account")}: ${String(rows)} people merged into the companies they work at, as the grain check warned.`;
      const meridian = accounts.find((account) => account.entity === MERIDIAN_ENTITY);
      return `${plural(rows, "row")}, ${plural(accounts.length, "account")}. ${MERIDIAN_NAME}'s ${plural(meridian?.rows.length ?? 0, "row")} are one account, ${MERIDIAN_ENTITY}.`;
    }
  }
}

/* ── "Play it for me" ─────────────────────────────────────────────────────── */

/** The analysis' answer as actions, in the order it lands: the key, then the mapping. */
export function analysisSteps(state: DeskState): DeskAction[] {
  const asked = reduceDesk(state, { type: "ask" });
  const key = aiKey(asked);
  return [
    { type: "ask" },
    ...(key ? [{ type: "suggestKey", key } as const] : []),
    ...aiQueue(asked).map((suggestion) => ({ type: "suggest", suggestion }) as const),
    { type: "answered" },
  ];
}

/**
 * The usual path, as actions: a contacts export dropped on the Accounts desk
 * and caught by the grain check, the accounts file put back instead, AI asked
 * and its answer taken, the second name column tried on Company and the first
 * kept, the column AI left mapped by hand, and the accounts found.
 */
export function playScript(): DeskAction[] {
  const steps: DeskAction[] = [
    { type: "reset" },
    { type: "file", file: "contacts" },
    { type: "file", file: "accounts" },
  ];
  steps.push(...analysisSteps(startFor("accounts")));
  steps.push(
    { type: "place", column: DECOY.column, target: DECOY.attribute },
    { type: "resolve", use: "kept" },
    { type: "place", column: LEFT_FOR_YOU.column, target: LEFT_FOR_YOU.attribute },
    { type: "fold" },
  );
  return steps;
}

/** Every status the desk can print along the usual path, for the copy test. */
export function scriptedStatuses(): string[] {
  let state = DESK_START;
  const out = [statusOf(state)];
  for (const action of playScript()) {
    state = reduceDesk(state, action);
    out.push(statusOf(state));
  }
  return out;
}

/** The desk at the end of the usual path: the poster a reader can reach in one press. */
export const DESK_PLAYED: DeskState = playScript().reduce(reduceDesk, DESK_START);
