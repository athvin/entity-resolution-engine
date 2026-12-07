import { NORA_EXAMPLE } from "@/components/marketing/scene/examples";
import { MERIDIAN_SOURCES } from "@/components/marketing/scene/meridian";

/**
 * The founder tour's sample data (#1406): a CSV a founder loads through the
 * real source wizard, built from the Meridian Supply story the marketing site
 * tells, so the names they meet in the product are the ones they just read.
 *
 * Two variants, one per entity type a founder can choose at signup. Each is
 * the story's own records plus a seeded crowd around them:
 *
 * - **The story's three records** (Meridian Supply for accounts, Nora Ellison
 *   for people), exactly as `meridian.ts` and `examples.ts` hold them. Two of
 *   them are the clear duplicate the site shows, and the third is its close
 *   pair: a person decides that one.
 * - **A clear non-match**: a namesake that shares nothing else.
 * - **A crowd** of fictional companies or people, some of them entered twice
 *   or three times in the ways real exports differ (case, a legal suffix, a
 *   phone's punctuation, `www.`, "St" for "Street").
 *
 * Everything is fictional: `.example` domains and 555-01xx phone numbers,
 * which are reserved for fiction. Deterministic: the same code always builds
 * the same bytes, which is what lets a test hold the committed files to it.
 * Regenerate with `pnpm gen:samples` after changing the story.
 */

export type SampleKind = "person" | "account";

/** Where the tour fetches each variant from (`public/samples/`). */
export const SAMPLE_PATHS: Readonly<Record<SampleKind, string>> = {
  account: "/samples/meridian-sample-account.csv",
  person: "/samples/meridian-sample-person.csv",
};

/** What the tour names the source it adds. */
export const SAMPLE_SOURCE_NAME = "meridian_sample";

/** The crowd's size before its duplicates. */
const CROWD = 150;

/** mulberry32: small, seeded, and the same on every platform. */
function seeded(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function pick<T>(random: () => number, items: readonly T[]): T {
  const item = items[Math.floor(random() * items.length)];
  if (item === undefined) throw new Error("pick from an empty list");
  return item;
}

const PLACES = [
  { city: "San Francisco", state: "CA", postal: "94107", area: "415" },
  { city: "Chicago", state: "IL", postal: "60614", area: "312" },
  { city: "Portland", state: "OR", postal: "97209", area: "503" },
  { city: "Austin", state: "TX", postal: "78701", area: "512" },
  { city: "Denver", state: "CO", postal: "80202", area: "303" },
  { city: "Boston", state: "MA", postal: "02110", area: "617" },
  { city: "Seattle", state: "WA", postal: "98101", area: "206" },
  { city: "Atlanta", state: "GA", postal: "30303", area: "404" },
] as const;

type Place = (typeof PLACES)[number];

const STREETS = [
  "Mercer",
  "Larch",
  "Harbor",
  "Juniper",
  "Alder",
  "Kestrel",
  "Quarry",
  "Willow",
  "Foundry",
  "Granite",
  "Orchard",
  "Beacon",
] as const;
const STREET_KINDS = [
  ["St", "Street"],
  ["Ave", "Avenue"],
  ["Rd", "Road"],
  ["Blvd", "Boulevard"],
] as const;

const COMPANY_FIRST = [
  "Atlas",
  "Bright",
  "Cedar",
  "Delta",
  "Ember",
  "Fern",
  "Granite",
  "Harbor",
  "Iron",
  "Juniper",
  "Kite",
  "Lumen",
  "Maple",
  "North",
  "Orbit",
  "Pioneer",
  "Quill",
  "Ridge",
  "Summit",
  "Tidewater",
] as const;
const COMPANY_SECOND = [
  "Analytics",
  "Logistics",
  "Foods",
  "Outfitters",
  "Health",
  "Robotics",
  "Textiles",
  "Freight",
  "Studios",
  "Labs",
] as const;
const SUFFIXES = ["Inc.", "LLC", "Co", "Ltd"] as const;

const GIVEN = [
  "Ada",
  "Ben",
  "Chloe",
  "Dev",
  "Elena",
  "Farid",
  "Grace",
  "Hiro",
  "Imani",
  "Jonas",
  "Keiko",
  "Liam",
  "Maya",
  "Niko",
  "Olu",
  "Priya",
  "Quinn",
  "Rosa",
  "Sam",
  "Tomas",
] as const;
const FAMILY = [
  "Abara",
  "Brennan",
  "Castillo",
  "Dahl",
  "Eze",
  "Fischer",
  "Gupta",
  "Haddad",
  "Ivanova",
  "Jensen",
  "Kowalski",
  "Lindqvist",
  "Moreau",
  "Nakamura",
  "Okafor",
] as const;

function phone(area: string, line: number): string {
  return `(${area}) 555-01${String(line).padStart(2, "0")}`;
}

/** Ways one export writes a phone that another wrote differently. */
function rewritePhone(value: string, variant: number): string {
  const digits = value.replace(/\D/g, "");
  const area = digits.slice(0, 3);
  const rest = `${digits.slice(3, 6)}.${digits.slice(6)}`;
  return variant % 2 === 0
    ? `${area}.${rest}`
    : `+1 ${area} ${digits.slice(3, 6)} ${digits.slice(6)}`;
}

function date(random: () => number): string {
  const month = 1 + Math.floor(random() * 11);
  const day = 1 + Math.floor(random() * 27);
  return `2026-${String(month).padStart(2, "0")}-${String(day).padStart(2, "0")}`;
}

/** A CSV field, quoted only when it has to be. */
function field(value: string): string {
  return /[",\n]/.test(value) ? `"${value.replace(/"/g, '""')}"` : value;
}

function csv(header: readonly string[], rows: readonly (readonly string[])[]): string {
  return `${[header, ...rows].map((row) => row.map(field).join(",")).join("\n")}\n`;
}

const MERIDIAN_PLACE = PLACES[0];

export const ACCOUNT_HEADER = [
  "account_id",
  "company_name",
  "website",
  "phone",
  "street",
  "city",
  "state",
  "postal_code",
  "updated_at",
] as const;

export const PERSON_HEADER = [
  "contact_id",
  "first_name",
  "last_name",
  "email",
  "phone",
  "address",
  "city",
  "state",
  "postal_code",
  "birth_date",
  "updated_at",
] as const;

/** The records the tour talks about, by id, so tests can find them. */
export const SAMPLE_STORY = {
  account: {
    duplicate: ["A-0001", "A-0002"],
    close: ["A-0001", "A-0003"],
    nonMatch: "A-0004",
  },
  person: {
    duplicate: ["P-0001", "P-0002"],
    close: ["P-0001", "P-0003"],
    nonMatch: "P-0004",
  },
} as const;

function accountRows(): string[][] {
  const random = seeded(1042);
  const rows: string[][] = [];
  let seq = 0;
  const id = () => `A-${String(++seq).padStart(4, "0")}`;
  // The story's three records, as the site holds them.
  for (const source of MERIDIAN_SOURCES) {
    rows.push([
      id(),
      source.raw.name,
      source.raw.domain,
      source.raw.phone,
      source.raw.address,
      MERIDIAN_PLACE.city,
      MERIDIAN_PLACE.state,
      MERIDIAN_PLACE.postal,
      source.updated,
    ]);
  }
  // The namesake: same words in the name, nothing else in common.
  rows.push([
    id(),
    "Meridian Supply Group",
    "meridiangroup.example",
    phone("503", 77),
    "900 Quarry Rd",
    "Portland",
    "OR",
    "97209",
    "2026-08-19",
  ]);
  for (let n = 0; n < CROWD; n += 1) {
    const place: Place = pick(random, PLACES);
    const first = COMPANY_FIRST[n % COMPANY_FIRST.length] ?? "Atlas";
    const second =
      COMPANY_SECOND[Math.floor(n / COMPANY_FIRST.length) % COMPANY_SECOND.length] ?? "Labs";
    const name = `${first} ${second}`;
    const slug = `${first}${second}`.toLowerCase();
    const [short, long] = pick(random, STREET_KINDS);
    const number = 10 + Math.floor(random() * 890);
    const street = pick(random, STREETS);
    const base = [
      id(),
      name,
      `${slug}.example`,
      phone(place.area, n % 100),
      `${String(number)} ${street} ${short}`,
      place.city,
      place.state,
      place.postal,
      date(random),
    ];
    rows.push(base);
    // One in five is exported again elsewhere; one in eighteen, twice more.
    const copies = n % 18 === 7 ? 2 : n % 5 === 2 ? 1 : 0;
    for (let copy = 0; copy < copies; copy += 1) {
      rows.push([
        id(),
        copy === 0
          ? `${name.toUpperCase()} ${pick(random, SUFFIXES)}`
          : `${name} ${pick(random, SUFFIXES)}`,
        copy === 0 ? `www.${slug}.example` : `https://${slug}.example`,
        rewritePhone(base[3] ?? "", copy),
        `${String(number)} ${street} ${long}`,
        place.city,
        place.state,
        place.postal,
        date(random),
      ]);
    }
  }
  return rows;
}

function personRows(): string[][] {
  const random = seeded(3108);
  const rows: string[][] = [];
  let seq = 0;
  const id = () => `P-${String(++seq).padStart(4, "0")}`;
  const chicago = PLACES[1];
  for (const source of NORA_EXAMPLE.sources) {
    const [given = "", ...family] = source.raw.name.split(" ");
    rows.push([
      id(),
      given,
      family.join(" "),
      source.raw.email,
      source.raw.phone,
      source.raw.address,
      chicago.city,
      chicago.state,
      chicago.postal,
      source.raw.born,
      source.updated,
    ]);
  }
  // The namesake: the same name, and nothing else in common.
  rows.push([
    id(),
    "Nora",
    "Ellison",
    "n.ellison@harborlabs.example",
    phone("206", 63),
    "7 Beacon Rd",
    "Seattle",
    "WA",
    "98101",
    "1971-11-23",
    "2026-06-02",
  ]);
  for (let n = 0; n < CROWD; n += 1) {
    const place: Place = pick(random, PLACES);
    const given = GIVEN[n % GIVEN.length] ?? "Ada";
    const family = FAMILY[Math.floor(n / GIVEN.length + n) % FAMILY.length] ?? "Dahl";
    const handle = `${given}.${family}${n % 7 === 0 ? String(n) : ""}`.toLowerCase();
    const [short, long] = pick(random, STREET_KINDS);
    const number = 1 + Math.floor(random() * 300);
    const street = pick(random, STREETS);
    const born = `19${String(60 + Math.floor(random() * 40))}-${String(1 + Math.floor(random() * 12)).padStart(2, "0")}-${String(1 + Math.floor(random() * 28)).padStart(2, "0")}`;
    const base = [
      id(),
      given,
      family,
      `${handle}@mail.example`,
      phone(place.area, n % 100),
      `${String(number)} ${street} ${short}`,
      place.city,
      place.state,
      place.postal,
      born,
      date(random),
    ];
    rows.push(base);
    const copies = n % 18 === 7 ? 2 : n % 5 === 2 ? 1 : 0;
    for (let copy = 0; copy < copies; copy += 1) {
      rows.push([
        id(),
        copy === 0 ? given.toUpperCase() : given,
        copy === 0 ? family.toUpperCase() : family,
        copy === 0 ? `${handle.replace(".", "_")}@mail.example` : `${handle}@Mail.example`,
        rewritePhone(base[4] ?? "", copy),
        `${String(number)} ${street} ${long}`,
        place.city,
        place.state,
        place.postal,
        copy === 0 ? born : "",
        date(random),
      ]);
    }
  }
  return rows;
}

/** The CSV the tour loads for a dataset of this kind. */
export function meridianSampleCsv(kind: SampleKind): string {
  return kind === "account" ? csv(ACCOUNT_HEADER, accountRows()) : csv(PERSON_HEADER, personRows());
}
