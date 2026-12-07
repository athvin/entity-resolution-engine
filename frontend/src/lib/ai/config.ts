import "server-only";
import { eq } from "drizzle-orm";

import { forward, type EffectiveOrgAccess } from "@/lib/bff/proxy";
import { db, schema } from "@/lib/db";
import { open, seal } from "@/lib/db/crypto";
import { env } from "@/lib/env";
import {
  DEFAULT_MODELS,
  deploymentUnavailable,
  resolveAi,
  type AiDeployment,
  type AiPurpose,
  type AiResolved,
  type AiSettingsRow,
  type AiUnavailable,
} from "./resolve";

/**
 * The pseudo-role the BYO key is sealed under.
 *
 * The vault's AAD is `${org}\0${role}`, and the real roles are
 * `viewer|steward|admin`, so `ai` cannot collide with any of them: an erserver
 * credential row copied into `org_ai_settings` fails to decrypt rather than
 * being used as a model key, and the reverse holds too.
 */
const VAULT_ROLE = "ai";

/**
 * Where the org's AI switch lives (#1613).
 *
 * **er-server owns the switch and the model; this app owns only the key.** An
 * AI decision made after a scheduled run happens in er-server with nobody
 * signed in, and it must read the same row a person's request does — so
 * `enabled: false` stops every AI path from one place. The bring-your-own key
 * stays sealed here until er-server can seal keys of its own; er-server only
 * learns that the org HAS one (`own_key`), because unattended work runs on
 * the deployment key and an org with its own is not run unattended.
 *
 * `erweb.org_ai_settings` keeps `enabled`/`model` written in step, so a
 * rollback to a release that reads them finds the current choice.
 */
interface ServerAiSettings {
  enabled: boolean;
  model: string | null;
  own_key: boolean;
  configured: boolean;
  updated_by: string | null;
  updated_at: string | null;
}

function settingsPath(access: EffectiveOrgAccess): string {
  return `/v1/orgs/${access.org}/ai-settings`;
}

async function readServer(access: EffectiveOrgAccess): Promise<ServerAiSettings> {
  return forward<ServerAiSettings>(access, settingsPath(access));
}

async function writeServer(
  access: EffectiveOrgAccess,
  body: { enabled: boolean; model: string | null; own_key: boolean },
): Promise<ServerAiSettings> {
  return forward<ServerAiSettings>(access, settingsPath(access), {
    method: "PUT",
    role: "admin",
    body,
  });
}

/**
 * er-server's row, copying this app's older row across the first time it is
 * missing there.
 *
 * Before #1613 the choice lived only in `erweb.org_ai_settings`. An org that
 * switched AI off there must not read as "inherited, on" to the job that
 * decides review pairs, so the first read that finds er-server unconfigured
 * and a row here writes the row's choice up. That write is the app restoring
 * the org admin's own earlier choice, not the caller's, which is why it goes
 * as the org's admin service key whatever role is reading. A failed copy
 * degrades to this app's row for the decision at hand, and is retried on the
 * next read.
 */
async function serverSettings(
  access: EffectiveOrgAccess,
  row: StoredRow,
): Promise<ServerAiSettings | null> {
  const server = await readServer(access);
  if (server.configured || row === null) return server;
  try {
    return await writeServer(
      { ...access, role: "admin" },
      { enabled: row.enabled, model: row.model, own_key: row.ciphertext !== null },
    );
  } catch {
    return null;
  }
}

/**
 * The switch and model in force, for `resolveAi`: er-server's row when the org
 * has chosen, else this app's row, else null (inherit).
 */
function effective(server: ServerAiSettings | null, row: StoredRow): AiSettingsRow | null {
  if (server?.configured) {
    return { enabled: server.enabled, model: server.model, hasKey: row?.ciphertext != null };
  }
  return asSettings(row);
}

/** What the settings surface may know. Deliberately has no `apiKey` field. */
export interface AiSettingsView {
  /** The effective state, with the no-row case already resolved to a boolean. */
  enabled: boolean;
  /** Null when inheriting the deployment default for each surface. */
  model: string | null;
  /** Whether a bring-your-own key is stored — never the key, nor a hint of it. */
  key_set: boolean;
  key_set_at: string | null;
  /** Whether this tenant has ever been configured, as opposed to inheriting. */
  configured: boolean;
  updated_by: string | null;
  updated_at: string | null;
  /** Whether the deployment can make calls on its own — a key on the
   * first-party API, a region on Bedrock. False means the toggle cannot help
   * without a key of the org's own. (The name predates Bedrock, which needs no
   * key; the wire shape is kept.) */
  deployment_has_key: boolean;
}

async function readRow(org: string) {
  const database = await db();
  const rows = await database
    .select()
    .from(schema.orgAiSettings)
    .where(eq(schema.orgAiSettings.org, org))
    .limit(1);
  return rows[0] ?? null;
}

function credentialKey(): Buffer {
  return Buffer.from(env().ERWEB_CREDENTIAL_KEY, "base64");
}

type StoredRow = Awaited<ReturnType<typeof readRow>>;

/**
 * The stored key's plaintext, or null when there is none or it will not open.
 *
 * A decrypt failure is swallowed rather than thrown: a tenant whose key was
 * sealed under a rotated `ERWEB_CREDENTIAL_KEY` should get the same clean 503
 * as an unconfigured one, not a 500 from a route that was asked a perfectly
 * reasonable question. `resolveAi` reports it as unreadable rather than absent,
 * because `hasKey` and the plaintext are passed separately.
 */
function decrypt(org: string, row: StoredRow): string | null {
  if (row?.ciphertext == null || row.nonce == null) return null;
  try {
    return open(credentialKey(), org, VAULT_ROLE, {
      ciphertext: row.ciphertext,
      nonce: row.nonce,
    });
  } catch {
    return null;
  }
}

function asSettings(row: StoredRow): AiSettingsRow | null {
  return row === null
    ? null
    : { enabled: row.enabled, model: row.model, hasKey: row.ciphertext !== null };
}

/**
 * An organization's own model key, opened, or null when it has none (or it
 * will not open). For the public API's AI operations (#1618): a caller there
 * has an API key, not a session, so there is no `EffectiveOrgAccess` to
 * resolve through — and none is needed, because er-server decides whether to
 * use the key (only for an org it records as bringing its own) after its own
 * auth has matched the caller to the org. A key handed over for a request the
 * server then refuses is never spent and never echoed.
 */
export async function sealedOrgKey(org: string): Promise<string | null> {
  return decrypt(org, await readRow(org));
}

/** The effective configuration for one call, or why there isn't one. */
export async function resolveAiConfig(
  access: EffectiveOrgAccess,
  purpose: AiPurpose,
): Promise<AiResolved | AiUnavailable> {
  const row = await readRow(access.org);
  const server = await serverSettings(access, row);
  return resolveAi(effective(server, row), decrypt(access.org, row), aiDeployment(), purpose);
}

/**
 * What `writeAiSettings(org, _, write)` would make effective, resolved without
 * writing anything.
 *
 * This exists so the PUT handler can verify the configuration it is about to
 * save with one call and no branching. The merge has to happen here because
 * only this module can read the stored key: verifying the *submitted* fields
 * alone would check a new model id against the deployment key while the
 * tenant's own stored key is what the call will really use.
 */
export async function previewAiConfig(
  access: EffectiveOrgAccess,
  write: AiSettingsWrite,
  purpose: AiPurpose,
): Promise<AiResolved | AiUnavailable> {
  const row = await readRow(access.org);
  const current = effective(await serverSettings(access, row), row);
  const storedKey = decrypt(access.org, row);
  const key = write.apiKey === undefined ? storedKey : write.apiKey;
  const merged: AiSettingsRow = {
    enabled: write.enabled,
    model: write.model === undefined ? (current?.model ?? null) : write.model,
    hasKey: key !== null,
  };
  return resolveAi(merged, key, aiDeployment(), purpose);
}

/**
 * The deployment's own provider, from the environment (#1812). Each model
 * falls back to its provider's default: the first-party API and Bedrock name
 * the same model differently.
 */
export function aiDeployment(): AiDeployment {
  const settings = env();
  const provider = settings.ERWEB_AI_PROVIDER;
  return {
    provider,
    apiKey: settings.ANTHROPIC_API_KEY,
    baseUrl: settings.ANTHROPIC_BASE_URL,
    awsRegion: settings.AWS_REGION,
    assistantModel: settings.ERWEB_ASSISTANT_MODEL ?? DEFAULT_MODELS[provider],
    enrichModel: settings.ERWEB_ENRICH_MODEL ?? DEFAULT_MODELS[provider],
  };
}

/** The settings surface's read. Resolves the no-row case so the UI shows the
 * state that is actually in force rather than an empty form. */
export async function readAiSettings(access: EffectiveOrgAccess): Promise<AiSettingsView> {
  const row = await readRow(access.org);
  const server = await serverSettings(access, row);
  const settings = effective(server, row);
  const deploymentHasKey = deploymentUnavailable(aiDeployment()) === null;
  const chosen = server?.configured === true;
  return {
    enabled: settings?.enabled ?? deploymentHasKey,
    model: settings?.model ?? null,
    key_set: row?.ciphertext != null,
    key_set_at: row?.keySetAt?.toISOString() ?? null,
    configured: settings !== null,
    updated_by: (chosen ? server.updated_by : null) ?? row?.updatedBy ?? null,
    // No `?.` after `updatedAt`: the column is NOT NULL, unlike `keySetAt`.
    updated_at: (chosen ? server.updated_at : null) ?? row?.updatedAt.toISOString() ?? null,
    deployment_has_key: deploymentHasKey,
  };
}

export interface AiSettingsWrite {
  enabled: boolean;
  /** `undefined` leaves the stored value; `null` clears it to the default. */
  model?: string | null | undefined;
  /** `undefined` leaves the stored key; `null` deletes it. */
  apiKey?: string | null | undefined;
}

/**
 * Upsert the row.
 *
 * `undefined` means "leave alone" and `null` means "clear", which is why the
 * write takes the two separately rather than letting absence mean clear: a PUT
 * that omitted `api_key` would otherwise silently delete a working key every
 * time an admin flipped the toggle.
 */
export async function writeAiSettings(
  access: EffectiveOrgAccess,
  by: string,
  write: AiSettingsWrite,
): Promise<void> {
  const org = access.org;
  const database = await db();
  const existing = await readRow(org);
  const current = effective(await serverSettings(access, existing), existing);

  let ciphertext = existing?.ciphertext ?? null;
  let nonce = existing?.nonce ?? null;
  let keySetAt = existing?.keySetAt ?? null;
  if (write.apiKey === null) {
    ciphertext = null;
    nonce = null;
    keySetAt = null;
  } else if (write.apiKey !== undefined) {
    const sealed = seal(credentialKey(), org, VAULT_ROLE, write.apiKey);
    ciphertext = sealed.ciphertext;
    nonce = sealed.nonce;
    keySetAt = new Date();
  }

  const model = write.model === undefined ? (current?.model ?? null) : write.model;
  const values = {
    org,
    enabled: write.enabled,
    model,
    ciphertext,
    nonce,
    keySetAt,
    updatedBy: by,
    updatedAt: new Date(),
  };
  await database
    .insert(schema.orgAiSettings)
    .values(values)
    .onConflictDoUpdate({ target: schema.orgAiSettings.org, set: values });
  // The key first, then the switch: a failure here surfaces as a failed save
  // the admin retries, and the key write above is idempotent.
  await writeServer(access, { enabled: write.enabled, model, own_key: ciphertext !== null });
}
