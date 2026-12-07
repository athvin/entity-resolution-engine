// @vitest-environment node
import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * The connection and binding routes (#1608): which guard each method calls
 * at which role, what reaches er-server, and what is refused before it does.
 *
 * The statements that matter: every write asks for admin and every read for
 * viewer; a dataset route calls the DATASET guard (the authz gate accepts the
 * org guard there too, so only a test notices the wrong one); a connection
 * body always names its provider; and a body carrying anything the form did
 * not mean to send — a field of the other direction, an identity field on a
 * patch — is refused here rather than forwarded.
 */

const state = vi.hoisted(() => ({
  guards: [] as { guard: string; args: unknown[] }[],
  forwarded: [] as {
    path: string;
    options: Record<string, unknown> & { searchParams?: URLSearchParams };
  }[],
}));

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
    requireOrgAccess: vi.fn((...args: unknown[]) => {
      state.guards.push({ guard: "org", args });
      return Promise.resolve({ org: "acme-dev", role: "admin" });
    }),
    requireDatasetAccess: vi.fn((...args: unknown[]) => {
      state.guards.push({ guard: "dataset", args });
      return Promise.resolve({ org: "acme-dev", role: "admin" });
    }),
    forward: vi.fn((_access: unknown, path: string, options: Record<string, unknown> = {}) => {
      state.forwarded.push({ path, options });
      return Promise.resolve({ ok: true });
    }),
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

const connections = await import("@/app/api/orgs/[org]/connections/route");
const connection = await import("@/app/api/orgs/[org]/connections/[connectionId]/route");
const connectionTest = await import("@/app/api/orgs/[org]/connections/[connectionId]/test/route");
const awsPrincipal = await import("@/app/api/orgs/[org]/connections/aws-principal/route");
const bindings = await import("@/app/api/orgs/[org]/datasets/[ds]/bindings/route");
const binding = await import("@/app/api/orgs/[org]/datasets/[ds]/bindings/[bindingId]/route");
const deliveries =
  await import("@/app/api/orgs/[org]/datasets/[ds]/bindings/[bindingId]/deliveries/route");

function request(body?: unknown): Request {
  return new Request("http://local/api", {
    method: "POST",
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
}

const org = { params: Promise.resolve({ org: "acme-dev" }) };
const one = { params: Promise.resolve({ org: "acme-dev", connectionId: "c/1" }) };
const ds = { params: Promise.resolve({ org: "acme-dev", ds: "default" }) };
const bound = { params: Promise.resolve({ org: "acme-dev", ds: "default", bindingId: "b/1" }) };

beforeEach(() => {
  state.guards.length = 0;
  state.forwarded.length = 0;
});

const S3 = {
  provider: "s3",
  name: "acme-drops",
  directions: ["ingress"],
  settings: { bucket: "b", prefix: "p", region: "us-east-1", role_arn: "arn" },
};

const SALESFORCE = {
  provider: "salesforce",
  name: "acme-prod",
  directions: ["ingress", "egress"],
  instance_url: "https://acme.my.salesforce.com",
  client_id: "key",
  client_secret: "secret",
};

describe("the connections routes", () => {
  it("lists for a viewer, and registers, patches, tests and retires for an admin", async () => {
    expect((await connections.GET(request(), org)).status).toBe(200);
    expect((await connections.POST(request(S3), org)).status).toBe(201);
    expect((await connection.GET(request(), one)).status).toBe(200);
    expect((await connection.PATCH(request({ display_name: "Drops" }), one)).status).toBe(200);
    expect((await connection.DELETE(request(), one)).status).toBe(200);
    expect((await connectionTest.POST(request(), one)).status).toBe(200);

    expect(state.guards.map((g) => [g.guard, g.args[1]])).toEqual([
      ["org", "viewer"],
      ["org", "admin"],
      ["org", "viewer"],
      ["org", "admin"],
      ["org", "admin"],
      ["org", "admin"],
    ]);
    expect(state.forwarded.map((f) => [f.options.method ?? "GET", f.path])).toEqual([
      ["GET", "/v1/orgs/acme-dev/connections"],
      ["POST", "/v1/orgs/acme-dev/connections"],
      ["GET", "/v1/orgs/acme-dev/connections/c%2F1"],
      ["PATCH", "/v1/orgs/acme-dev/connections/c%2F1"],
      ["DELETE", "/v1/orgs/acme-dev/connections/c%2F1"],
      ["POST", "/v1/orgs/acme-dev/connections/c%2F1/test"],
    ]);
    for (const write of state.forwarded.filter((f) => f.options.method !== undefined)) {
      expect(write.options.role).toBe("admin");
    }
  });

  it("reads the deployment's AWS principal as a viewer (#1662)", async () => {
    expect((await awsPrincipal.GET(request(), org)).status).toBe(200);
    expect(state.guards.map((g) => [g.guard, g.args[1]])).toEqual([["org", "viewer"]]);
    expect(state.forwarded.map((f) => [f.options.method ?? "GET", f.path])).toEqual([
      ["GET", "/v1/orgs/acme-dev/connections/aws-principal"],
    ]);
  });

  it("forwards a Salesforce registration with its secret, and an S3 one with its settings", async () => {
    await connections.POST(request(SALESFORCE), org);
    await connections.POST(request(S3), org);
    expect(state.forwarded.map((f) => f.options.body)).toEqual([SALESFORCE, S3]);
  });

  it("refuses a body without a provider, which er-server would read as the old shape", async () => {
    const legacy: Record<string, unknown> = { ...SALESFORCE };
    delete legacy.provider;
    expect((await connections.POST(request(legacy), org)).status).toBe(422);
    expect((await connections.POST(request({ ...S3, directions: [] }), org)).status).toBe(422);
    expect(
      (await connections.POST(request({ ...S3, settings: { bucket: "b" } }), org)).status,
    ).toBe(422);
    // A field of the other provider is not carried along.
    expect((await connections.POST(request({ ...S3, client_secret: "x" }), org)).status).toBe(422);
    expect((await connections.POST(request(undefined), org)).status).toBe(422);
    expect(state.forwarded).toHaveLength(0);
  });

  it("patches only the label and the directions", async () => {
    expect((await connection.PATCH(request({ directions: ["egress"] }), one)).status).toBe(200);
    expect(
      (await connection.PATCH(request({ instance_url: "https://evil.example" }), one)).status,
    ).toBe(422);
    expect((await connection.PATCH(request({ directions: [] }), one)).status).toBe(422);
    expect(state.forwarded).toHaveLength(1);
  });
});

const SOURCE = {
  direction: "ingress",
  connection_id: "c1",
  source: "crm",
  cadence: "0 6 * * *",
  read: { object: "Account", mode: "incremental" },
};

const DESTINATION = {
  direction: "egress",
  connection_id: "c2",
  result_kinds: ["golden"],
  format: "csv",
  trigger: "after_run",
};

describe("the bindings routes", () => {
  it("guards every method with the dataset guard: viewer to read, admin to change", async () => {
    expect((await bindings.GET(request(), ds)).status).toBe(200);
    expect((await bindings.POST(request(SOURCE), ds)).status).toBe(201);
    expect((await binding.PATCH(request({ cadence: "0 7 * * *" }), bound)).status).toBe(200);
    expect((await binding.DELETE(request(), bound)).status).toBe(200);

    expect(state.guards.map((g) => [g.guard, g.args[1], g.args[2]])).toEqual([
      ["dataset", "default", "viewer"],
      ["dataset", "default", "admin"],
      ["dataset", "default", "admin"],
      ["dataset", "default", "admin"],
    ]);
    expect(state.forwarded.map((f) => [f.options.method ?? "GET", f.path, f.options.role])).toEqual(
      [
        ["GET", "/v1/orgs/acme-dev/datasets/default/bindings", undefined],
        ["POST", "/v1/orgs/acme-dev/datasets/default/bindings", "admin"],
        ["PATCH", "/v1/orgs/acme-dev/datasets/default/bindings/b%2F1", "admin"],
        ["DELETE", "/v1/orgs/acme-dev/datasets/default/bindings/b%2F1", "admin"],
      ],
    );
  });

  it("forwards each direction's shape as it came", async () => {
    await bindings.POST(request(SOURCE), ds);
    await bindings.POST(request(DESTINATION), ds);
    expect(state.forwarded.map((f) => f.options.body)).toEqual([SOURCE, DESTINATION]);
  });

  it("refuses a body that mixes the directions, or lacks what its direction needs", async () => {
    expect((await bindings.POST(request({ ...SOURCE, format: "csv" }), ds)).status).toBe(422);
    expect(
      (await bindings.POST(request({ ...DESTINATION, cadence: "0 6 * * *" }), ds)).status,
    ).toBe(422);
    expect((await bindings.POST(request({ ...SOURCE, cadence: "" }), ds)).status).toBe(422);
    expect((await bindings.POST(request({ ...DESTINATION, result_kinds: [] }), ds)).status).toBe(
      422,
    );
    expect((await bindings.POST(request({ ...SOURCE, direction: "sideways" }), ds)).status).toBe(
      422,
    );
    expect(state.forwarded).toHaveLength(0);
  });

  it("will not patch a binding's identity", async () => {
    for (const identity of [
      { connection_id: "c9" },
      { direction: "egress" },
      { source: "billing" },
    ]) {
      expect((await binding.PATCH(request(identity), bound)).status).toBe(422);
    }
    expect(state.forwarded).toHaveLength(0);
  });
});

describe("a destination's deliveries route (#1607)", () => {
  it("reads the journal as a viewer and delivers as a steward, through the dataset guard", async () => {
    const read = await deliveries.GET(new Request("http://local/api?limit=20&state=sent"), bound);
    expect(read.status).toBe(200);
    expect((await deliveries.POST(request({}), bound)).status).toBe(202);
    expect((await deliveries.POST(request({ run_id: "r1" }), bound)).status).toBe(202);

    expect(state.guards.map((g) => [g.guard, g.args[1], g.args[2]])).toEqual([
      ["dataset", "default", "viewer"],
      ["dataset", "default", "steward"],
      ["dataset", "default", "steward"],
    ]);
    const path = "/v1/orgs/acme-dev/datasets/default/bindings/b%2F1/deliveries";
    expect(
      state.forwarded.map((f) => [
        f.options.method ?? "GET",
        f.path,
        f.options.role,
        f.options.body,
        f.options.searchParams?.toString(),
      ]),
    ).toEqual([
      // Only `limit` is passed on; er-server clamps it.
      ["GET", path, undefined, undefined, "limit=20"],
      ["POST", path, "steward", {}, undefined],
      ["POST", path, "steward", { run_id: "r1" }, undefined],
    ]);
  });

  it("refuses a body that is not a delivery request before er-server sees it", async () => {
    for (const body of [{ run_id: "" }, { run_id: 7 }, { kind: "golden" }, null]) {
      expect((await deliveries.POST(request(body), bound)).status).toBe(422);
    }
    expect((await deliveries.POST(request(), bound)).status).toBe(422);
    expect(state.forwarded).toHaveLength(0);
  });
});
