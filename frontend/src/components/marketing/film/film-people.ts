import { NORA_EXAMPLE } from "../scene/examples";

/**
 * The contacts in the record film. Fictional, under the rules examples.ts sets:
 * `.example` domains, 555-01xx numbers, and only the cleaning the product does
 * (case, plus tags and phone formats). Nora Ellison leads: her records are the
 * ones the Customers dataset shows further down the page.
 */

/** The systems DupeZero connects to today (story-model.ts, CUSTOM_SOURCES). */
export const FILM_SOURCES = ["Salesforce", "CSV upload", "API", "S3 files"] as const;

export type Profile = { name: string; email: string; phone: string };
/** The same record as its system holds it, and as it is cleaned to compare. */
export type SourceProfile = { source: number; raw: Profile; clean: Profile };
export type Person = { golden: Profile; records: readonly SourceProfile[] };

const goldenValue = (field: string) =>
  NORA_EXAMPLE.golden.find((value) => value.field === field)?.value ?? "";

const NORA: Person = {
  golden: {
    name: NORA_EXAMPLE.name,
    email: goldenValue("Email"),
    phone: goldenValue("Phone"),
  },
  records: NORA_EXAMPLE.sources.map(({ raw, clean }, source) => ({ source, raw, clean })),
};

/** Everyone else: a name, a line number, and the systems that hold them. */
const OTHERS = [
  ["Marcus Webb", "0131", [0, 1, 3]],
  ["Priya Raman", "0142", [0, 2]],
  ["Tomas Keller", "0107", [1, 2, 3]],
  ["Amara Osei", "0163", [0, 3]],
  ["Helen Brandt", "0125", [0, 1, 2, 3]],
  ["Diego Fuentes", "0119", [1, 3]],
  ["Mei Tanaka", "0154", [0, 1, 2]],
  ["Samuel Price", "0176", [2]],
  ["Leila Haddad", "0138", [0, 1, 3]],
  ["Owen Gallagher", "0111", [0, 2, 3]],
  ["Ingrid Solberg", "0182", [1, 2]],
  ["Rafael Costa", "0149", [0, 1, 2, 3]],
  ["Grace Whitfield", "0167", [3]],
  ["Anton Petrov", "0190", [0, 1, 2]],
  ["Yusuf Demir", "0103", [1, 2, 3]],
] as const satisfies readonly (readonly [string, string, readonly number[]])[];

/** How each system writes the same person down. */
const HABITS: readonly ((name: string, line: string) => Profile)[] = [
  (name, line) => ({ name, email: address(name), phone: `(312) 555-${line}` }),
  (name, line) => ({
    name: name.toUpperCase(),
    email: address(name).toUpperCase(),
    phone: `312.555.${line}`,
  }),
  (name, line) => ({
    name: name.toLowerCase(),
    email: address(name).replace("@", "+app@"),
    phone: `+1312555${line}`,
  }),
  (name, line) => ({
    name: name.replace(/ (.+)/, (surname) => surname.toUpperCase()),
    email: address(name).replace("mail", "Mail"),
    phone: `312 555 ${line}`,
  }),
];

function address(name: string): string {
  return `${name.toLowerCase().replace(" ", ".")}@mail.example`;
}

export const PEOPLE: readonly Person[] = [
  NORA,
  ...OTHERS.map(([name, line, sources]): Person => {
    const phone = `+1 312 555 ${line}`;
    const golden = { name, email: address(name), phone };
    return {
      golden,
      records: sources.map((source) => ({
        source,
        raw: HABITS[source]?.(name, line) ?? golden,
        clean: { ...golden, name: name.toLowerCase() },
      })),
    };
  }),
];
/** Nora's place in PEOPLE, and her two records that land between the thresholds. */
export const LEAD = 0;
export const LEAD_CLOSE_PAIR = [0, 2] as const;
