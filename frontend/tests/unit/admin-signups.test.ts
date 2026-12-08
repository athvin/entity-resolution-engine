// @vitest-environment node
import { eq } from "drizzle-orm";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

import type { Identity } from "@/lib/auth/session";

/**
 * The staff Sign-ups view and its CSV export (#1846), through the real route
 * handlers over a real (PGlite) database: only staff reach it (anyone else
 * gets the console's 404), rows come newest first with what is already stored,
 * the filters and pages narrow it on the server, and every export writes an
 * audit row — who, when, the filter and the row count — with every cell
 * escaped and formula-guarded.
 */

process.env.ERWEB_DATABASE_URL = "pglite://memory";
process.env.ERWEB_SESSION_SECRET = "test-session-secret-test-session-secret";
process.env.ERWEB_CREDENTIAL_KEY = "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=";
process.env.ERSERVER_OPERATOR_TOKEN = "test-operator-token";
delete process.env.ERWEB_TEST_FIXTURES;

const identityFromCookies = vi.hoisted(() => vi.fn<() => Promise<Identity | null>>());
vi.mock("@/lib/auth/session", () => ({ identityFromCookies }));
vi.mock("next/headers", () => ({ headers: () => Promise.resolve(new Headers()) }));

const { db, schema } = await import("@/lib/db");
const { GET: list } = await import("@/app/api/admin/signups/route");
const { GET: exportCsv } = await import("@/app/api/admin/signups/export/route");
const { SIGNUPS_EXPORT_ACTION } = await import("@/lib/bff/signups");
const { companyDomain, pageSummary, parseSignupFilter, signupQuery } =
  await import("@/lib/domain/signups");

function who(overrides: Partial<Identity["user"]> = {}, rest: Partial<Identity> = {}): Identity {
  return {
    sessionId: "s-staff",
    user: {
      id: "u-staff",
      email: "ops@dupezero.com",
      displayName: "Ops",
      isSuperAdmin: true,
      ...overrides,
    },
    memberships: [],
    impersonating: null,
    ...rest,
  };
}

const STAFF = who();
const MEMBER = who({ id: "u-ada", email: "ada@acme.test", isSuperAdmin: false });

function at(day: string): Date {
  return new Date(`${day}T10:00:00Z`);
}

async function get(path: string, identity: Identity | null = STAFF) {
  identityFromCookies.mockResolvedValue(identity);
  const url = `https://app.test${path}`;
  return path.startsWith("/api/admin/signups/export")
    ? exportCsv(new Request(url))
    : list(new Request(url));
}

interface Page {
  rows: {
    email: string;
    display_name: string;
    providers: string[];
    company_domain: string | null;
    workspaces: { org: string; name: string | null; role: string }[];
    created_at: string;
    last_sign_in_at: string | null;
    marketing_opt_in_at: string | null;
  }[];
  total: number;
  page: number;
  page_size: number;
  providers: string[];
}

beforeAll(async () => {
  const database = await db();
  await database.insert(schema.users).values([
    {
      id: "u-staff",
      email: "ops@dupezero.com",
      passwordHash: null,
      displayName: "Ops",
      isSuperAdmin: true,
      createdAt: at("2026-11-01"),
    },
    {
      id: "u-ada",
      email: "ada@acme.test",
      passwordHash: "argon-hash",
      displayName: "Ada",
      createdAt: at("2026-12-01"),
    },
    {
      id: "u-bo",
      email: "bo@gmail.com",
      passwordHash: null,
      displayName: '=HYPERLINK("http://evil.test","click"), "Bo"',
      createdAt: at("2026-12-03"),
      marketingOptInAt: at("2026-12-03"),
    },
    {
      id: "u-cy",
      email: "cy@globex.test",
      passwordHash: null,
      displayName: "Cy\nSecond line",
      createdAt: at("2026-12-05"),
      marketingOptInAt: at("2026-12-06"),
    },
  ]);
  await database.insert(schema.identities).values([
    {
      id: "i-bo",
      userId: "u-bo",
      provider: "google",
      subject: "sub-bo",
      emailAtLink: "bo@gmail.com",
      hdAtLink: null,
      lastLoginAt: at("2026-12-07"),
    },
    {
      id: "i-cy",
      userId: "u-cy",
      provider: "google",
      subject: "sub-cy",
      emailAtLink: "cy@globex.test",
      hdAtLink: "globex.com",
      lastLoginAt: at("2026-12-05"),
    },
  ]);
  await database.insert(schema.orgsRegistry).values({ org: "acme", displayName: "Acme Inc" });
  await database.insert(schema.orgMembers).values([
    { userId: "u-ada", org: "acme", role: "admin" },
    { userId: "u-cy", org: "acme", role: "viewer" },
    { userId: "u-cy", org: "globex", role: "steward" },
  ]);
  await database.insert(schema.sessions).values({
    id: "sess-ada",
    userId: "u-ada",
    tokenHash: "t-ada",
    createdAt: at("2026-12-06"),
    expiresAt: at("2026-12-30"),
  });
});

beforeEach(() => {
  identityFromCookies.mockReset();
});

describe("who may see it", () => {
  it("answers 404 to a signed-in non-staff user, for the list and the export", async () => {
    expect((await get("/api/admin/signups", MEMBER)).status).toBe(404);
    expect((await get("/api/admin/signups/export", MEMBER)).status).toBe(404);
  });

  it("answers 401 with no session", async () => {
    expect((await get("/api/admin/signups", null)).status).toBe(401);
    expect((await get("/api/admin/signups/export", null)).status).toBe(401);
  });

  it("answers 404 to staff while impersonating a tenant", async () => {
    const viewingAs = who({}, { impersonating: { org: "acme", role: "admin" } as never });
    expect((await get("/api/admin/signups", viewingAs)).status).toBe(404);
    expect((await get("/api/admin/signups/export", viewingAs)).status).toBe(404);
  });

  it("an export refused to a non-member writes no audit row", async () => {
    await get("/api/admin/signups/export", MEMBER);
    const database = await db();
    const rows = await database
      .select()
      .from(schema.audit)
      .where(eq(schema.audit.userId, MEMBER.user.id));
    expect(rows).toEqual([]);
  });
});

describe("the list", () => {
  it("is newest first, with what is already stored about each person", async () => {
    const page = (await (await get("/api/admin/signups")).json()) as Page;
    expect(page.total).toBe(4);
    expect(page.rows.map((row) => row.email)).toEqual([
      "cy@globex.test",
      "bo@gmail.com",
      "ada@acme.test",
      "ops@dupezero.com",
    ]);
    const [cy, bo, ada] = page.rows;
    // Google's hosted domain wins over the address; a consumer mailbox says nothing.
    expect(cy?.company_domain).toBe("globex.com");
    expect(bo?.company_domain).toBeNull();
    expect(ada?.company_domain).toBe("acme.test");
    expect(cy?.providers).toEqual(["google"]);
    expect(ada?.providers).toEqual(["password"]);
    expect(cy?.workspaces).toEqual([
      { org: "acme", name: "Acme Inc", role: "viewer" },
      { org: "globex", name: null, role: "steward" },
    ]);
    // A Google sign-in, or the newest session still held.
    expect(bo?.last_sign_in_at).toBe(at("2026-12-07").toISOString());
    expect(ada?.last_sign_in_at).toBe(at("2026-12-06").toISOString());
    expect(page.rows[3]?.last_sign_in_at).toBeNull();
    expect(cy?.marketing_opt_in_at).toBe(at("2026-12-06").toISOString());
    expect(ada?.marketing_opt_in_at).toBeNull();
    expect(page.providers).toEqual(["google", "password"]);
  });

  it("filters by date range (inclusive), provider and opt-in on the server", async () => {
    const range = (await (
      await get("/api/admin/signups?from=2026-12-01&to=2026-12-03")
    ).json()) as Page;
    expect(range.rows.map((row) => row.email)).toEqual(["bo@gmail.com", "ada@acme.test"]);

    const google = (await (await get("/api/admin/signups?provider=google")).json()) as Page;
    expect(google.rows.map((row) => row.email)).toEqual(["cy@globex.test", "bo@gmail.com"]);

    const password = (await (await get("/api/admin/signups?provider=password")).json()) as Page;
    expect(password.rows.map((row) => row.email)).toEqual(["ada@acme.test"]);

    const optedIn = (await (await get("/api/admin/signups?opted_in=1")).json()) as Page;
    expect(optedIn.total).toBe(2);
    expect(optedIn.rows.map((row) => row.email)).toEqual(["cy@globex.test", "bo@gmail.com"]);
  });

  it("pages on the server, and a page past the end is empty rather than an error", async () => {
    const response = await get("/api/admin/signups?page=2");
    expect(response.status).toBe(200);
    const page = (await response.json()) as Page;
    expect(page).toMatchObject({ page: 2, page_size: 50, total: 4, rows: [] });
  });
});

describe("the export", () => {
  async function exportAudit() {
    const database = await db();
    return database
      .select()
      .from(schema.audit)
      .where(eq(schema.audit.action, SIGNUPS_EXPORT_ACTION));
  }

  it("downloads the filtered set as CSV, and audits who, when, the filter and the count", async () => {
    const before = (await exportAudit()).length;
    const response = await get("/api/admin/signups/export?opted_in=1&provider=google");
    expect(response.status).toBe(200);
    expect(response.headers.get("content-type")).toBe("text/csv; charset=utf-8");
    expect(response.headers.get("content-disposition")).toMatch(
      /^attachment; filename="signups-\d{4}-\d{2}-\d{2}\.csv"$/,
    );
    const csv = await response.text();
    const lines = csv.split("\r\n");
    expect(lines[0]).toBe(
      "email,display_name,sign_in_methods,company_domain,workspaces,created_at,last_sign_in_at,marketing_opt_in_at",
    );

    const rows = await exportAudit();
    expect(rows).toHaveLength(before + 1);
    const row = rows.at(-1);
    expect(row).toMatchObject({
      userId: STAFF.user.id,
      actingRole: "super_admin",
      sessionId: STAFF.sessionId,
      detail: { filter: { provider: "google", opted_in: true }, rows: 2 },
    });
    expect(row?.at).toBeInstanceOf(Date);
  });

  it("escapes quotes, commas and newlines, and defuses a leading formula", async () => {
    const csv = await (await get("/api/admin/signups/export?provider=google")).text();
    // The name that starts `=` is prefixed with an apostrophe, then quoted
    // because it holds commas and quotes, with each quote doubled.
    expect(csv).toContain(`"'=HYPERLINK(""http://evil.test"",""click""), ""Bo"""`);
    // A newline inside a name stays inside one quoted field.
    expect(csv).toContain(`"Cy\nSecond line"`);
    // A field with nothing to escape is written bare.
    expect(csv).toContain(`,globex.com,acme (viewer); globex (steward),`);
  });

  it("audits an export that matched nobody, with its count", async () => {
    const response = await get("/api/admin/signups/export?from=2030-01-01");
    expect(response.status).toBe(200);
    expect((await response.text()).split("\r\n").filter(Boolean)).toHaveLength(1);
    const row = (await exportAudit()).at(-1);
    expect(row?.detail).toEqual({ filter: { from: "2030-01-01" }, rows: 0 });
  });
});

describe("the pure parts", () => {
  it("reads a company domain from hd, else a non-consumer email domain", () => {
    expect(companyDomain("a@gmail.com", ["acme.com"])).toBe("acme.com");
    expect(companyDomain("a@Acme.COM")).toBe("acme.com");
    for (const consumer of ["gmail.com", "outlook.com", "proton.me", "icloud.com", "aol.com"]) {
      expect(companyDomain(`a@${consumer}`)).toBeNull();
    }
    expect(companyDomain("not-an-address")).toBeNull();
    expect(companyDomain("a@")).toBeNull();
  });

  it("parses only well-formed filters, and round-trips them through a query string", () => {
    expect(
      parseSignupFilter(
        new URLSearchParams("from=2026-02-31&to=yesterday&provider=Google!&opted_in=yes"),
      ),
    ).toEqual({ from: null, to: null, provider: null, optedIn: false });
    const filter = { from: "2026-12-01", to: "2026-12-08", provider: "google", optedIn: true };
    expect(parseSignupFilter(signupQuery(filter, 3))).toEqual(filter);
    expect(signupQuery(filter, 3).get("page")).toBe("3");
  });

  it("summarises a page honestly", () => {
    expect(pageSummary(1, 50, 0)).toBe("No one");
    expect(pageSummary(1, 50, 123)).toBe("1–50 of 123");
    expect(pageSummary(3, 50, 123)).toBe("101–123 of 123");
    expect(pageSummary(9, 50, 1)).toBe("1 person");
  });
});
