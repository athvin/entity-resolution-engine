/**
 * Which provider, which credential and which model an org's AI call uses — as
 * a pure function of the stored row and the deployment environment.
 *
 * Split out of `config.ts` because every rule below is invisible when wrong.
 * None of them throws: a mistake here sends a tenant's own key to the wrong
 * endpoint, or silently bills the deployment for a tenant that brought one,
 * and the only symptom is an upstream 401 nobody can attribute.
 */

/** The purpose decides only which deployment-default model applies. */
export type AiPurpose = "assistant" | "enrich";

/** Where the deployment's own model calls go (`ERWEB_AI_PROVIDER`, #1812). */
export type AiProvider = "anthropic" | "bedrock";

/** Each provider's default model, when the deployment names none. Neither
 * accepts the other's ids: Bedrock is invoked by inference profile. */
export const DEFAULT_MODELS: Record<AiProvider, string> = {
  anthropic: "claude-opus-5",
  bedrock: "us.anthropic.claude-opus-5-5",
};

/** The row in `erweb.org_ai_settings`, or null when the tenant has no row. */
export interface AiSettingsRow {
  enabled: boolean;
  model: string | null;
  /** Whether a bring-your-own key is stored. The plaintext is passed separately
   * so this module never has to hold a secret to make a decision. */
  hasKey: boolean;
}

/** The deployment-wide fallbacks, from `env()`. */
export interface AiDeployment {
  provider: AiProvider;
  apiKey: string | undefined;
  baseUrl: string | undefined;
  /** Bedrock's region; not read on the first-party API. */
  awsRegion: string | undefined;
  assistantModel: string;
  enrichModel: string;
}

/** The first-party Messages API, on a key. */
export interface AnthropicResolved {
  ok: true;
  provider: "anthropic";
  apiKey: string;
  /** Absent means the public Anthropic API. */
  baseUrl: string | undefined;
  model: string;
  /** Whose key is paying for this call. Surfaced so the settings page can say. */
  keySource: "org" | "deployment";
}

/** Claude on Amazon Bedrock, signed with the pod's AWS identity: there is no
 * key, so only the deployment can be paying. */
export interface BedrockResolved {
  ok: true;
  provider: "bedrock";
  awsRegion: string;
  /** An inference-profile id. */
  model: string;
  keySource: "deployment";
}

export type AiResolved = AnthropicResolved | BedrockResolved;

export interface AiUnavailable {
  ok: false;
  /** Why, in words a 503 body can carry. */
  reason: string;
}

/**
 * Whether the deployment can make calls on its own — the first-party API with
 * a key, or Bedrock with a region — and if not, why not.
 */
export function deploymentUnavailable(deployment: AiDeployment): string | null {
  if (deployment.provider === "bedrock") {
    return deployment.awsRegion === undefined || deployment.awsRegion === ""
      ? "AI is not configured for this deployment (ERWEB_AI_PROVIDER is bedrock and AWS_REGION is unset)"
      : null;
  }
  return deployment.apiKey === undefined || deployment.apiKey === ""
    ? "AI is not configured for this deployment (ANTHROPIC_API_KEY is unset)"
    : null;
}

/**
 * Resolve the effective AI configuration.
 *
 * Precedence, in the order the checks run:
 *
 * 1. **An explicit `enabled: false` wins over everything**, including a stored
 *    key. Switching AI off for a tenant has to be one toggle, not "delete the
 *    key as well" — otherwise the off state is unreachable for anyone on the
 *    deployment key.
 * 2. **No row means inherit**, not disable. See the table comment: a tenant
 *    that has never opened this page behaves exactly as it did when AI was a
 *    process-wide variable.
 * 3. **The org's key wins over the deployment's** when present, and always
 *    goes to the Anthropic API, whatever the deployment runs on.
 * 4. **The org's model overrides both surfaces' defaults** — on its own key,
 *    and on a first-party deployment. A Bedrock deployment invokes its own
 *    inference profiles: an org's choice is a first-party model id, which
 *    Bedrock does not know by that name, and the deployment pays.
 */
export function resolveAi(
  row: AiSettingsRow | null,
  orgApiKey: string | null,
  deployment: AiDeployment,
  purpose: AiPurpose,
): AiResolved | AiUnavailable {
  if (row !== null && !row.enabled) {
    return { ok: false, reason: "AI is switched off for this tenant" };
  }

  const defaultModel = purpose === "assistant" ? deployment.assistantModel : deployment.enrichModel;
  const model = row?.model ?? defaultModel;

  if (orgApiKey !== null && orgApiKey !== "") {
    // A tenant's own key is an Anthropic key, so it must go to the public
    // Anthropic API — NOT to `ANTHROPIC_BASE_URL`, and NOT to Bedrock. The two
    // are credentials for different services and the endpoint has to follow
    // the credential.
    return {
      ok: true,
      provider: "anthropic",
      apiKey: orgApiKey,
      baseUrl: undefined,
      model,
      keySource: "org",
    };
  }

  const unavailable = deploymentUnavailable(deployment);
  if (unavailable !== null) {
    // Distinguished from the switched-off case on purpose: one is a tenant
    // decision an admin can undo here, the other is a deployment that was never
    // configured and no tenant admin can fix.
    return {
      ok: false,
      reason: row?.hasKey
        ? // Unreachable through the UI today, but the row and the plaintext are
          // read independently, so a decrypt failure lands here rather than
          // pretending the deployment is unconfigured.
          "this tenant's stored AI key could not be read"
        : unavailable,
    };
  }

  if (deployment.provider === "bedrock") {
    return {
      ok: true,
      provider: "bedrock",
      // `deploymentUnavailable` refused an empty region above.
      awsRegion: deployment.awsRegion ?? "",
      model: defaultModel,
      keySource: "deployment",
    };
  }

  return {
    ok: true,
    provider: "anthropic",
    // `deploymentUnavailable` refused an absent key above.
    apiKey: deployment.apiKey ?? "",
    baseUrl: deployment.baseUrl,
    model,
    keySource: "deployment",
  };
}
