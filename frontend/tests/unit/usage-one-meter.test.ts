// @vitest-environment node
import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * One meter (#1696): the usage panel's route shows the model calls this app
 * makes and the ones er-server makes, each counted once under its own kind,
 * and an er-server with no meter (no Postgres) is a missing column, not a
 * failure.
 */

interface State {
  /** er-server's meter; null is an er-server with no meter (no Postgres). */
  server: { rows: unknown[] } | null;
  calls: { path: string; days: string | null }[];
}

const state = vi.hoisted((): State => ({ server: { rows: [] }, calls: [] }));

vi.mock("@/lib/bff/proxy", () => {
  class BffFailure extends Error {
    constructor(
      public status: number,
      public code: string,
      message: string,
    ) {
      super(message);
    }
  }
  return {
    BffFailure,
    requireOrgAccess: vi.fn(() => Promise.resolve({ org: "acme-dev", role: "viewer" })),
    forwardUnlessNotImplemented: vi.fn(
      (_access: unknown, path: string, options: { searchParams: URLSearchParams }) => {
        state.calls.push({ path, days: options.searchParams.get("days") });
        return Promise.resolve(state.server);
      },
    ),
    respond: async (run: () => Promise<Response>) => {
      try {
        return await run();
      } catch (error) {
        const failure = error as { status?: number; message: string };
        return Response.json({ detail: failure.message }, { status: failure.status ?? 500 });
      }
    },
  };
});

vi.mock("@/lib/usage/record", () => ({
  usageSince: vi.fn(() =>
    Promise.resolve([{ kind: "ai_assistant", unit: "tokens", units: 1200, events: 3 }]),
  ),
}));

const { GET } = await import("@/app/api/orgs/[org]/usage/route");

async function read(query = "") {
  const response = await GET(new Request(`http://local/api/orgs/acme-dev/usage${query}`), {
    params: Promise.resolve({ org: "acme-dev" }),
  });
  return (await response.json()) as { rows: { kind: string; units: number; events: number }[] };
}

beforeEach(() => {
  state.calls.length = 0;
  state.server = {
    rows: [
      { purpose: "review_adjudicate", calls: 5, abstentions: 1, tokens: 1700 },
      { purpose: "source_analysis", calls: 1, abstentions: 0, tokens: 500 },
    ],
  };
});

describe("the usage panel's one meter", () => {
  it("shows this app's calls and er-server's, each under its own kind", async () => {
    const body = await read("?days=7");
    expect(state.calls).toEqual([{ path: "/v1/orgs/acme-dev/ai-usage", days: "7" }]);
    expect(body.rows).toEqual([
      { kind: "review_adjudicate", unit: "tokens", units: 1700, events: 5 },
      { kind: "ai_assistant", unit: "tokens", units: 1200, events: 3 },
      { kind: "source_analysis", unit: "tokens", units: 500, events: 1 },
    ]);
  });

  it("folds a web kind whose calls moved into the purpose that replaced it", async () => {
    const { usageSince } = await import("@/lib/usage/record");
    vi.mocked(usageSince).mockResolvedValueOnce([
      { kind: "ai_assistant", unit: "tokens", units: 1200, events: 3 },
      { kind: "ai_adjudicate", unit: "tokens", units: 300, events: 2 },
      { kind: "ai_config_explain", unit: "tokens", units: 40, events: 1 },
    ]);
    const body = await read();
    expect(body.rows).toEqual([
      { kind: "review_adjudicate", unit: "tokens", units: 2000, events: 7 },
      { kind: "ai_assistant", unit: "tokens", units: 1200, events: 3 },
      { kind: "source_analysis", unit: "tokens", units: 500, events: 1 },
      { kind: "config_explain", unit: "tokens", units: 40, events: 1 },
    ]);
  });

  it("shows this app's calls alone when er-server keeps no meter", async () => {
    state.server = null;
    const body = await read();
    expect(body.rows.map((row) => row.kind)).toEqual(["ai_assistant"]);
  });
});
