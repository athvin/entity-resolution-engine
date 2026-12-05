import {
  MERIDIAN_ENTITY,
  MERIDIAN_GOLDEN,
  MERIDIAN_NAME,
  MERIDIAN_PAIRS,
  MERIDIAN_SOURCES,
  type Comparison,
} from "./meridian";

/**
 * The record each of Home 03's datasets follows through the dedupe close-up
 * (`dedupe-stage.tsx`): three source records, the two pairs the close-up
 * compares, and the golden record they fold into.
 *
 * Accounts follows Meridian Supply, assembled from `meridian.ts` itself, so
 * the default close-up is the one every other scene shows. Customers follows
 * a person, Nora Ellison; Suppliers follows Kestrel Fasteners, with the
 * records and source names the manufacturing page shows for the same entity
 * (`pages/solutions-content.ts`).
 *
 * Fictional presentation data only, held to `meridian.ts`'s rules: `.example`
 * domains, 555-01xx numbers (US, because phone cleaning is NANP only), and
 * only the cleaning and comparisons `docs/feature-inventory.md` marks
 * VERIFIED. The weights are illustrative; every score drawn from them goes
 * through `score.ts`, so nothing printed is typed by hand.
 */

export type ExampleValues = {
  name: string;
  email: string;
  phone: string;
  address: string;
  /** Further compared values (an account ID, a date of birth). */
  [field: string]: string;
};

export type ExampleSource = {
  key: string;
  /** How the record arrived. */
  label: string;
  /** The values as the source system holds them. */
  raw: ExampleValues;
  /** The cleaned copies used to compare. The originals stay attached. */
  clean: ExampleValues;
  /** When the source last changed the record; drives "the most recent value". */
  updated: string;
};

/** Two of the example's records and the evidence between them. */
export type ExamplePair = {
  between: readonly [string, string];
  comparisons: readonly Comparison[];
};

/** One surviving value on the golden record, and why it won. */
export type ExampleGolden = {
  field: string;
  value: string;
  from: string;
  /** Every source holding the surviving value. */
  held: readonly string[];
  /** The survivorship rule, worded as /features/golden-records lists it. */
  rule: string;
};

export type SceneExample = {
  entity: string;
  name: string;
  /** What one golden record stands for: the dataset's grain. */
  kind: "person" | "company";
  /** Three records, in the order the close-up lays them out. */
  sources: readonly [ExampleSource, ExampleSource, ExampleSource];
  pairs: {
    /** Lands between the two thresholds, so a person decides. */
    close: ExamplePair;
    /** Clears the auto-join threshold on its own. */
    clear: ExamplePair;
  };
  golden: readonly ExampleGolden[];
};

/** Accounts: the company the hero and every feature page follow. */
export const MERIDIAN_EXAMPLE = {
  entity: MERIDIAN_ENTITY,
  name: MERIDIAN_NAME,
  kind: "company",
  sources: MERIDIAN_SOURCES,
  pairs: {
    close: { between: ["salesforce", "api"], comparisons: MERIDIAN_PAIRS.close },
    clear: { between: ["salesforce", "csv"], comparisons: MERIDIAN_PAIRS.clear },
  },
  golden: MERIDIAN_GOLDEN,
} as const satisfies SceneExample;

/**
 * Customers: one person, three ways. The CSV row shouts her name and carries a
 * plus tag; the API record misspells the surname and gives her studio's
 * mailbox. The phone is one number in three formats.
 */
export const NORA_EXAMPLE = {
  entity: "E-3108",
  name: "Nora Ellison",
  kind: "person",
  sources: [
    {
      key: "salesforce",
      label: "Salesforce",
      raw: {
        name: "Nora Ellison",
        email: "nora.ellison@mail.example",
        phone: "(312) 555-0118",
        address: "41 Larch Ave.",
        born: "1988-03-07",
      },
      clean: {
        name: "nora ellison",
        email: "nora.ellison@mail.example",
        phone: "+1 312 555 0118",
        address: "41 · larch ave",
        born: "1988-03-07",
      },
      updated: "2026-07-14",
    },
    {
      key: "csv",
      label: "CSV upload",
      raw: {
        name: "NORA ELLISON",
        email: "Nora.Ellison+events@Mail.example",
        phone: "312.555.0118",
        address: "41 Larch Avenue, Apt 2B",
        born: "",
      },
      clean: {
        name: "nora ellison",
        email: "nora.ellison@mail.example",
        phone: "+1 312 555 0118",
        address: "41 · larch ave · apt 2b",
        born: "",
      },
      updated: "2026-09-30",
    },
    {
      key: "api",
      label: "API",
      raw: {
        name: "Nora Elison",
        email: "nora@ellisonstudio.example",
        phone: "+1 312 555 0118",
        address: "41 LARCH AVE",
        born: "",
      },
      clean: {
        name: "nora elison",
        email: "nora@ellisonstudio.example",
        phone: "+1 312 555 0118",
        address: "41 · larch ave",
        born: "",
      },
      updated: "2026-11-18",
    },
  ],
  pairs: {
    /** Salesforce and the API record: a typo and a different mailbox, so a person decides. */
    close: {
      between: ["salesforce", "api"],
      comparisons: [
        { field: "Name", level: "similar spelling", weight: 2.5 },
        { field: "Email", level: "different", weight: -2 },
        { field: "Phone", level: "exact", weight: 3.4 },
        { field: "Date of birth", level: "missing on one side", weight: 0 },
        { field: "Address", level: "number and street agree", weight: 4.8 },
      ],
    },
    /** Salesforce and the CSV row: everything agrees once cleaned. */
    clear: {
      between: ["salesforce", "csv"],
      comparisons: [
        { field: "Name", level: "exact once cleaned", weight: 6.4 },
        { field: "Email", level: "exact once cleaned", weight: 4.3 },
        { field: "Phone", level: "exact", weight: 3.4 },
        { field: "Date of birth", level: "missing on one side", weight: 0 },
        { field: "Address", level: "number and street agree", weight: 4.8 },
      ],
    },
  },
  golden: [
    {
      field: "Name",
      value: "Nora Ellison",
      from: "salesforce",
      held: ["salesforce"],
      rule: "the source you trust most",
    },
    {
      field: "Email",
      value: "nora@ellisonstudio.example",
      from: "api",
      held: ["api"],
      rule: "the most recent value",
    },
    {
      field: "Phone",
      value: "+1 312 555 0118",
      from: "salesforce",
      held: ["salesforce", "csv", "api"],
      rule: "the most common value",
    },
    {
      field: "Address",
      value: "41 Larch Avenue, Apt 2B",
      from: "csv",
      held: ["csv"],
      rule: "fields that belong together",
    },
  ],
} as const satisfies SceneExample;

/**
 * Suppliers: the manufacturing page's supplier, under the names it shows
 * there. The ERP and purchasing agree once the legal suffix goes; the quality
 * list knows it only as "Kestrel", with no vendor number or street number.
 */
export const KESTREL_EXAMPLE = {
  entity: "E-2742",
  name: "Kestrel Fasteners",
  kind: "company",
  sources: [
    {
      key: "erp",
      label: "ERP supplier",
      raw: {
        name: "Kestrel Fasteners",
        vendor: "VND-318",
        email: "Sales@Kestrel.example",
        phone: "414-555-0137",
        address: "900 Foundry Rd.",
      },
      clean: {
        name: "kestrel fasteners",
        vendor: "vnd-318",
        email: "sales@kestrel.example",
        phone: "+1 414 555 0137",
        address: "900 · foundry rd",
      },
      updated: "2026-06-02",
    },
    {
      key: "purchasing",
      label: "Purchasing",
      raw: {
        name: "KESTREL FASTENERS LTD",
        vendor: "vnd-318",
        email: "sales@kestrel.example",
        phone: "(414) 555-0137",
        address: "900 Foundry Road, Dock 4",
      },
      clean: {
        name: "kestrel fasteners",
        vendor: "vnd-318",
        email: "sales@kestrel.example",
        phone: "+1 414 555 0137",
        address: "900 · foundry rd · dock 4",
      },
      updated: "2026-09-21",
    },
    {
      key: "quality",
      label: "Quality list",
      raw: {
        name: "Kestrel",
        vendor: "",
        email: "quality@kestrel.example",
        phone: "(414) 555-0137",
        address: "Foundry Road",
      },
      clean: {
        name: "kestrel",
        vendor: "",
        email: "quality@kestrel.example",
        phone: "+1 414 555 0137",
        address: "foundry rd",
      },
      updated: "2026-11-09",
    },
  ],
  pairs: {
    /** The ERP and the quality list: one name is short, so a person decides. */
    close: {
      between: ["erp", "quality"],
      comparisons: [
        { field: "Name", level: "similar spelling", weight: 2.5 },
        { field: "Vendor ID", level: "missing on one side", weight: 0 },
        { field: "Email", level: "same domain, different name", weight: 1.2 },
        { field: "Phone", level: "exact", weight: 3.4 },
        { field: "Address", level: "street agrees", weight: 1.5 },
      ],
    },
    /** The ERP and purchasing: everything agrees once cleaned. */
    clear: {
      between: ["erp", "purchasing"],
      comparisons: [
        { field: "Vendor ID", level: "exact", weight: 7.1 },
        { field: "Name", level: "exact once cleaned", weight: 6.4 },
        { field: "Email", level: "exact once cleaned", weight: 4.3 },
        { field: "Phone", level: "exact", weight: 3.4 },
        { field: "Address", level: "number and street agree", weight: 4.8 },
      ],
    },
  },
  golden: [
    {
      field: "Name",
      value: "Kestrel Fasteners",
      from: "erp",
      held: ["erp"],
      rule: "the source you trust most",
    },
    {
      field: "Email",
      value: "quality@kestrel.example",
      from: "quality",
      held: ["quality"],
      rule: "the most recent value",
    },
    {
      field: "Phone",
      value: "+1 414 555 0137",
      from: "erp",
      held: ["erp", "purchasing", "quality"],
      rule: "the most common value",
    },
    {
      field: "Address",
      value: "900 Foundry Road, Dock 4",
      from: "purchasing",
      held: ["purchasing"],
      rule: "fields that belong together",
    },
  ],
} as const satisfies SceneExample;
