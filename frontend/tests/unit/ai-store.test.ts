// @vitest-environment node
//
// NOT the suite's default jsdom, and this is load-bearing rather than tidiness.
// jsdom installs its own `Uint8Array` global, so a Node `Buffer` fails
// `instanceof Uint8Array` under it — and PGlite's bytea serializer tests
// exactly that, rejecting every sealed key with "Invalid input for bytea type".
// It is purely an artifact of the test environment (in the Next.js server
// runtime a Buffer is a Uint8Array, which is why the Playwright tier's fixtures
// seal credentials into PGlite without trouble), but it means ANY future test
// that writes through the vault has to declare this too.
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { EffectiveOrgAccess } from "@/lib/bff/proxy";

/**
 * The AI-settings store, against a real database.
 *
 * `src/lib/ai/config.ts` is the only place a tenant's model key is written,
 * read and decrypted, and the three behaviours worth proving all involve state
 * that no pure test can hold:
 *
 * - **the vault round-trip** — a key sealed on write must open on read, under
 *   the `ai` pseudo-role, and must NOT open as an erserver credential;
 * - **the three-state merge** — `previewAiConfig` has to combine a pending
 *   write with the stored row, because the PUT verifies what it is about to
 *   save and only this module can read the stored key;
 * - **`undefined` versus `null`** on a partial write, which is the difference
 *   between leaving a tenant's key alone and deleting it.
 *
 * - **er-server owns the switch** (#1613): the model and `enabled` are read
 *   from and written to `GET`/`PUT /v1/orgs/{org}/ai-settings`, faked here at
 *   `forward`, and an older row in this app is copied up the first time
 *   er-server has none.
 *
 * PGlite (in-process WASM Postgres) for the reason `bff-members.test.ts` gives:
 * `db()` already applies the committed drizzle migrations against it, and
 * mocking drizzle here would test the mock rather than the upsert.
 *
 * Env is set before any import, because `env()` parses `process.env` lazily on
 * first use and caches it for the process.
 */

process.env.ERWEB_DATABASE_URL = "pglite://memory";
process.env.ERWEB_SESSION_SECRET = "test-session-secret-test-session-secret";
process.env.ERWEB_CREDENTIAL_KEY = "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=";
process.env.ERSERVER_OPERATOR_TOKEN = "test-operator-token";
process.env.ANTHROPIC_API_KEY = "deployment-key";
process.env.ANTHROPIC_BASE_URL = "https://bedrock.example/anthropic";
process.env.ERWEB_ASSISTANT_MODEL = "claude-opus-5";
process.env.ERWEB_ENRICH_MODEL = "claude-haiku-4-5-20251001";
delete process.env.ERWEB_TEST_FIXTURES;

/**
 * er-server's side, at the one seam the module calls it through. Each call is
 * recorded with the role it went as, because the copy-up runs as the org's
 * admin whatever role is reading.
 */
interface ServerRow {
  enabled: boolean;
  model: string | null;
  own_key: boolean;
  configured: boolean;
  updated_by: string | null;
  updated_at: string | null;
}
const upstream = vi.hoisted(() => ({
  rows: new Map<string, ServerRow>(),
  calls: [] as { method: string; path: string; role: string; body: unknown }[],
  failPuts: false,
}));

vi.mock("@/lib/bff/proxy", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/bff/proxy")>();
  return {
    ...actual,
    forward: vi.fn(
      (
        access: EffectiveOrgAccess,
        path: string,
        options: { method?: string; role?: string; body?: unknown } = {},
      ) => {
        const method = options.method ?? "GET";
        upstream.calls.push({ method, path, role: options.role ?? "viewer", body: options.body });
        if (path !== `/v1/orgs/${access.org}/ai-settings`) {
          return Promise.reject(new Error(`unexpected upstream path ${path}`));
        }
        if (method === "PUT") {
          if (upstream.failPuts) return Promise.reject(new Error("er-server is down"));
          const body = options.body as { enabled: boolean; model: string | null; own_key: boolean };
          const row: ServerRow = {
            ...body,
            configured: true,
            updated_by: "user:service",
            updated_at: "2026-12-05T00:00:00+00:00",
          };
          upstream.rows.set(access.org, row);
          return Promise.resolve(row);
        }
        return Promise.resolve(
          upstream.rows.get(access.org) ?? {
            enabled: true,
            model: null,
            own_key: false,
            configured: false,
            updated_by: null,
            updated_at: null,
          },
        );
      },
    ),
  };
});

const { db, schema } = await import("@/lib/db");
const { open } = await import("@/lib/db/crypto");
const ai = await import("@/lib/ai/config");

const ORG = "acme-dev";
const BY = "admin@acme.dev";

function accessAs(role: EffectiveOrgAccess["role"]): EffectiveOrgAccess {
  return {
    identity: { user: { email: BY } } as EffectiveOrgAccess["identity"],
    org: ORG,
    role,
    viaOperator: false,
  };
}
const ACCESS = accessAs("admin");

beforeEach(async () => {
  const database = await db();
  await database.delete(schema.orgAiSettings);
  upstream.rows.clear();
  upstream.calls.length = 0;
  upstream.failPuts = false;
});

describe("the no-row default", () => {
  it("reports an unconfigured tenant as inheriting an enabled deployment", async () => {
    const view = await ai.readAiSettings(ACCESS);
    expect(view.configured).toBe(false);
    expect(view.enabled).toBe(true);
    expect(view.deployment_has_key).toBe(true);
    expect(view.key_set).toBe(false);
    expect(view.model).toBeNull();
  });

  it("resolves to the deployment key, endpoint and per-surface model", async () => {
    const assistant = await ai.resolveAiConfig(ACCESS, "assistant");
    expect(assistant.ok).toBe(true);
    expect(assistant.ok && assistant.provider).toBe("anthropic");
    if (assistant.ok && assistant.provider === "anthropic") {
      expect(assistant.apiKey).toBe("deployment-key");
      expect(assistant.baseUrl).toBe("https://bedrock.example/anthropic");
      expect(assistant.model).toBe("claude-opus-5");
    }
    const enrich = await ai.resolveAiConfig(ACCESS, "enrich");
    expect(enrich.ok && enrich.model).toBe("claude-haiku-4-5-20251001");
  });
});

describe("the vault round-trip", () => {
  it("seals on write and opens on read", async () => {
    await ai.writeAiSettings(ACCESS, BY, { enabled: true, apiKey: "sk-ant-tenant" });
    const resolved = await ai.resolveAiConfig(ACCESS, "assistant");
    expect(resolved.ok).toBe(true);
    expect(resolved.ok && resolved.provider).toBe("anthropic");
    if (resolved.ok && resolved.provider === "anthropic") {
      expect(resolved.apiKey).toBe("sk-ant-tenant");
      expect(resolved.keySource).toBe("org");
      // The rule from `resolve.ts`: a tenant key goes to the public API, not to
      // this deployment's Bedrock endpoint.
      expect(resolved.baseUrl).toBeUndefined();
    }
  });

  it("stores ciphertext, not the key", async () => {
    await ai.writeAiSettings(ACCESS, BY, { enabled: true, apiKey: "sk-ant-tenant" });
    const database = await db();
    const [row] = await database.select().from(schema.orgAiSettings);
    expect(row?.ciphertext).toBeDefined();
    // The plaintext must not appear anywhere in the stored bytes.
    expect(row?.ciphertext?.toString("utf8")).not.toContain("sk-ant-tenant");
  });

  it("binds the AAD to the `ai` pseudo-role, so a credential row cannot cross over", async () => {
    await ai.writeAiSettings(ACCESS, BY, { enabled: true, apiKey: "sk-ant-tenant" });
    const database = await db();
    const [row] = await database.select().from(schema.orgAiSettings);
    const key = Buffer.from(process.env.ERWEB_CREDENTIAL_KEY ?? "", "base64");
    const sealed = {
      ciphertext: row?.ciphertext ?? Buffer.alloc(0),
      nonce: row?.nonce ?? Buffer.alloc(0),
    };
    // Opens as `ai`…
    expect(open(key, ORG, "ai", sealed)).toBe("sk-ant-tenant");
    // …and refuses under every real erserver role, which is the whole point of
    // choosing a pseudo-role outside `viewer|steward|admin`.
    for (const role of ["viewer", "steward", "admin"]) {
      expect(() => open(key, ORG, role, sealed), role).toThrow();
    }
    // And under another org, as the vault's own test asserts.
    expect(() => open(key, "globex", "ai", sealed)).toThrow();
  });

  it("never returns the key through the settings view", async () => {
    await ai.writeAiSettings(ACCESS, BY, { enabled: true, apiKey: "sk-ant-tenant" });
    const view = await ai.readAiSettings(ACCESS);
    expect(view.key_set).toBe(true);
    expect(view.key_set_at).not.toBeNull();
    // There is no field that could carry it, and no value in the object that is
    // the key — asserted over the serialized form so a future field is caught.
    expect(JSON.stringify(view)).not.toContain("sk-ant-tenant");
  });
});

describe("a partial write leaves what it does not mention", () => {
  beforeEach(async () => {
    await ai.writeAiSettings(ACCESS, BY, {
      enabled: true,
      model: "claude-sonnet-5",
      apiKey: "sk-ant-tenant",
    });
  });

  it("keeps the stored key when `apiKey` is undefined", async () => {
    // THE data-loss case: flipping the toggle must not delete the key.
    await ai.writeAiSettings(ACCESS, BY, { enabled: false });
    const view = await ai.readAiSettings(ACCESS);
    expect(view.key_set).toBe(true);
    expect(view.enabled).toBe(false);
  });

  it("keeps the stored model when `model` is undefined", async () => {
    await ai.writeAiSettings(ACCESS, BY, { enabled: false });
    expect((await ai.readAiSettings(ACCESS)).model).toBe("claude-sonnet-5");
  });

  it("deletes the key on an explicit null, and falls back to the deployment", async () => {
    await ai.writeAiSettings(ACCESS, BY, { enabled: true, apiKey: null });
    const view = await ai.readAiSettings(ACCESS);
    expect(view.key_set).toBe(false);
    expect(view.key_set_at).toBeNull();
    const resolved = await ai.resolveAiConfig(ACCESS, "assistant");
    expect(resolved.ok && resolved.keySource).toBe("deployment");
  });

  it("clears the model on an explicit null, back to the per-surface default", async () => {
    await ai.writeAiSettings(ACCESS, BY, { enabled: true, model: null });
    expect((await ai.readAiSettings(ACCESS)).model).toBeNull();
    const enrich = await ai.resolveAiConfig(ACCESS, "enrich");
    expect(enrich.ok && enrich.model).toBe("claude-haiku-4-5-20251001");
  });

  it("upserts rather than duplicating, and re-stamps the author", async () => {
    await ai.writeAiSettings(ACCESS, "someone-else@acme.dev", { enabled: false });
    const database = await db();
    const rows = await database.select().from(schema.orgAiSettings);
    expect(rows).toHaveLength(1);
    expect(rows[0]?.updatedBy).toBe("someone-else@acme.dev");
  });
});

describe("previewAiConfig resolves a write without performing it", () => {
  it("writes nothing", async () => {
    await ai.previewAiConfig(ACCESS, { enabled: true, apiKey: "sk-ant-new" }, "assistant");
    const database = await db();
    expect(await database.select().from(schema.orgAiSettings)).toHaveLength(0);
    expect(upstream.calls.filter((c) => c.method === "PUT")).toHaveLength(0);
  });

  it("verifies the SUBMITTED key, not the stored one", async () => {
    await ai.writeAiSettings(ACCESS, BY, { enabled: true, apiKey: "sk-ant-old" });
    const preview = await ai.previewAiConfig(
      ACCESS,
      { enabled: true, apiKey: "sk-ant-new" },
      "assistant",
    );
    expect(preview.ok).toBe(true);
    expect(preview.ok && preview.provider).toBe("anthropic");
    if (preview.ok && preview.provider === "anthropic") expect(preview.apiKey).toBe("sk-ant-new");
  });

  it("verifies the STORED key when the write omits one", async () => {
    // The case that makes this function necessary: a PUT changing only the
    // model must be verified against the key the call will really use, which
    // is not in the request at all.
    await ai.writeAiSettings(ACCESS, BY, { enabled: true, apiKey: "sk-ant-old" });
    const preview = await ai.previewAiConfig(
      ACCESS,
      { enabled: true, model: "claude-sonnet-5" },
      "assistant",
    );
    expect(preview.ok).toBe(true);
    expect(preview.ok && preview.provider).toBe("anthropic");
    if (preview.ok && preview.provider === "anthropic") {
      expect(preview.apiKey).toBe("sk-ant-old");
      expect(preview.model).toBe("claude-sonnet-5");
      expect(preview.baseUrl).toBeUndefined();
    }
  });

  it("falls back to the deployment when the write clears the key", async () => {
    await ai.writeAiSettings(ACCESS, BY, { enabled: true, apiKey: "sk-ant-old" });
    const preview = await ai.previewAiConfig(ACCESS, { enabled: true, apiKey: null }, "assistant");
    expect(preview.ok).toBe(true);
    expect(preview.ok && preview.provider).toBe("anthropic");
    if (preview.ok && preview.provider === "anthropic") {
      expect(preview.apiKey).toBe("deployment-key");
      // And the endpoint comes back with it, since it is the deployment's key.
      expect(preview.baseUrl).toBe("https://bedrock.example/anthropic");
    }
  });

  it("inherits the stored model when the write omits one", async () => {
    await ai.writeAiSettings(ACCESS, BY, { enabled: true, model: "claude-sonnet-5" });
    const preview = await ai.previewAiConfig(ACCESS, { enabled: true }, "enrich");
    expect(preview.ok && preview.model).toBe("claude-sonnet-5");
  });
});

describe("er-server holds the switch (#1613)", () => {
  it("forwards every save, with whether the org brought a key", async () => {
    await ai.writeAiSettings(ACCESS, BY, {
      enabled: true,
      model: "claude-sonnet-5",
      apiKey: "sk-ant-tenant",
    });
    const put = upstream.calls.find((c) => c.method === "PUT");
    expect(put?.role).toBe("admin");
    // The key never crosses: er-server learns only that there is one.
    expect(put?.body).toEqual({ enabled: true, model: "claude-sonnet-5", own_key: true });
    expect(JSON.stringify(upstream.calls)).not.toContain("sk-ant-tenant");

    await ai.writeAiSettings(ACCESS, BY, { enabled: false, apiKey: null });
    expect(upstream.rows.get(ORG)).toMatchObject({
      enabled: false,
      model: "claude-sonnet-5",
      own_key: false,
    });
  });

  it("lets er-server's off win over this app's on", async () => {
    // The job that decides review pairs reads er-server's row, so a person's
    // request must too — or the two could disagree about whether AI is on.
    await ai.writeAiSettings(ACCESS, BY, { enabled: true });
    const written = upstream.rows.get(ORG);
    expect(written?.enabled).toBe(true);
    if (written === undefined) return;
    upstream.rows.set(ORG, { ...written, enabled: false });
    const resolved = await ai.resolveAiConfig(accessAs("viewer"), "assistant");
    expect(resolved.ok).toBe(false);
    expect((await ai.readAiSettings(accessAs("viewer"))).enabled).toBe(false);
  });

  it("takes the model from er-server's row", async () => {
    upstream.rows.set(ORG, {
      enabled: true,
      model: "claude-opus-5-5",
      own_key: false,
      configured: true,
      updated_by: "user:api",
      updated_at: "2026-12-05T00:00:00+00:00",
    });
    const resolved = await ai.resolveAiConfig(ACCESS, "enrich");
    expect(resolved.ok && resolved.model).toBe("claude-opus-5-5");
    expect((await ai.readAiSettings(ACCESS)).updated_by).toBe("user:api");
  });

  it("copies an older choice up the first time er-server has none", async () => {
    // An org that switched AI off before the switch moved: the first read,
    // by anyone, restores that choice where the unattended job reads it.
    const database = await db();
    await database.insert(schema.orgAiSettings).values({
      org: ORG,
      enabled: false,
      model: "claude-sonnet-5",
      updatedBy: BY,
    });
    const view = await ai.readAiSettings(accessAs("viewer"));
    expect(view.enabled).toBe(false);
    const put = upstream.calls.find((c) => c.method === "PUT");
    // As the org's admin service key, not as the viewer who happened to read.
    expect(put?.role).toBe("admin");
    expect(upstream.rows.get(ORG)).toMatchObject({
      enabled: false,
      model: "claude-sonnet-5",
      configured: true,
    });

    // Copied once: the next read finds it there and writes nothing.
    upstream.calls.length = 0;
    await ai.resolveAiConfig(accessAs("viewer"), "assistant");
    expect(upstream.calls.filter((c) => c.method === "PUT")).toHaveLength(0);
  });

  it("falls back to this app's row when the copy fails, and retries next time", async () => {
    const database = await db();
    await database.insert(schema.orgAiSettings).values({ org: ORG, enabled: false, updatedBy: BY });
    upstream.failPuts = true;
    const resolved = await ai.resolveAiConfig(accessAs("steward"), "assistant");
    expect(resolved.ok).toBe(false);
    upstream.failPuts = false;
    await ai.readAiSettings(accessAs("steward"));
    expect(upstream.rows.get(ORG)?.enabled).toBe(false);
  });

  it("copies nothing for an org that never chose anywhere", async () => {
    const view = await ai.readAiSettings(accessAs("viewer"));
    expect(view.configured).toBe(false);
    expect(upstream.calls.filter((c) => c.method === "PUT")).toHaveLength(0);
  });
});
