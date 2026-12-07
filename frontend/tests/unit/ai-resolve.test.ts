/**
 * Which key, endpoint and model an org's AI call resolves to.
 *
 * Every rule here is invisible when wrong — none of them throws, and the
 * symptom of each is an upstream 401 or 404 that names nothing about the tenant
 * whose settings caused it:
 *
 * - treating a missing row as "disabled" switches AI off for every existing
 *   tenant the moment the table ships;
 * - treating a stored key as overriding the off switch makes the off state
 *   unreachable;
 * - sending a tenant's Anthropic key to `ANTHROPIC_BASE_URL`, or to Bedrock,
 *   sends it to a service it is not a credential for, and the 401 reads as
 *   "your key is wrong";
 * - collapsing "unconfigured deployment" and "switched off" into one message
 *   tells an admin to fix something they cannot reach;
 * - on a Bedrock deployment (#1812), asking for a key that deployment does not
 *   need refuses every tenant, and sending an org's first-party model id to
 *   Bedrock fails on a name it does not know.
 */
import { describe, expect, it } from "vitest";

import {
  resolveAi,
  type AiDeployment,
  type AiResolved,
  type AiSettingsRow,
  type AiUnavailable,
  type AnthropicResolved,
} from "@/lib/ai/resolve";

/** A first-party deployment with a key and a base URL of its own. */
const ROUTED: AiDeployment = {
  provider: "anthropic",
  apiKey: "deployment-key",
  baseUrl: "https://gateway.example/anthropic",
  awsRegion: undefined,
  assistantModel: "claude-opus-5",
  enrichModel: "claude-haiku-4-5-20251001",
};

/** A deployment that was never given a key. */
const UNCONFIGURED: AiDeployment = { ...ROUTED, apiKey: undefined };

/** Claude on Amazon Bedrock: no key, a region, inference-profile ids. */
const BEDROCK: AiDeployment = {
  provider: "bedrock",
  apiKey: undefined,
  baseUrl: undefined,
  awsRegion: "us-east-2",
  assistantModel: "us.anthropic.claude-opus-5-5",
  enrichModel: "us.anthropic.claude-sonnet-5-5",
};

/** The first-party arm, or a failed expectation saying what came back. */
function anthropic(resolved: AiResolved | AiUnavailable): AnthropicResolved {
  expect(resolved.ok && resolved.provider).toBe("anthropic");
  if (!resolved.ok || resolved.provider !== "anthropic") throw new Error("not first-party");
  return resolved;
}

function row(over: Partial<AiSettingsRow> = {}): AiSettingsRow {
  return { enabled: true, model: null, hasKey: false, ...over };
}

describe("no row means inherit, not disable", () => {
  it("uses the deployment key and endpoint when the tenant has no row", () => {
    const resolved = resolveAi(null, null, ROUTED, "assistant");
    expect(resolved).toEqual({
      ok: true,
      provider: "anthropic",
      apiKey: "deployment-key",
      baseUrl: "https://gateway.example/anthropic",
      model: "claude-opus-5",
      keySource: "deployment",
    });
  });

  it("is unavailable only because the deployment has no key", () => {
    const resolved = resolveAi(null, null, UNCONFIGURED, "assistant");
    expect(resolved.ok).toBe(false);
    if (!resolved.ok) {
      // Names the deployment, not the tenant: a tenant admin reading this must
      // not go looking for a setting of their own to change.
      expect(resolved.reason).toContain("deployment");
    }
  });
});

describe("the off switch wins", () => {
  it("refuses when disabled even though the deployment has a key", () => {
    const resolved = resolveAi(row({ enabled: false }), null, ROUTED, "assistant");
    expect(resolved.ok).toBe(false);
    if (!resolved.ok) expect(resolved.reason).toContain("switched off");
  });

  it("refuses when disabled even though the tenant brought a key", () => {
    // The case that makes the off state reachable: if a stored key overrode the
    // toggle, switching AI off would also require deleting the key.
    const resolved = resolveAi(row({ enabled: false, hasKey: true }), "org-key", ROUTED, "enrich");
    expect(resolved.ok).toBe(false);
    if (!resolved.ok) expect(resolved.reason).toContain("switched off");
  });
});

describe("whose key pays", () => {
  it("prefers the tenant's key over the deployment's", () => {
    const resolved = anthropic(resolveAi(row({ hasKey: true }), "org-key", ROUTED, "assistant"));
    expect(resolved.apiKey).toBe("org-key");
    expect(resolved.keySource).toBe("org");
  });

  it("sends a tenant key to the PUBLIC API, never to the deployment's base URL", () => {
    // The rule that is pure correctness rather than preference: an Anthropic
    // key and a Bedrock endpoint are credentials and server for two different
    // services, so the endpoint has to follow the credential.
    const resolved = anthropic(resolveAi(row({ hasKey: true }), "org-key", ROUTED, "assistant"));
    expect(resolved.baseUrl).toBeUndefined();
  });

  it("keeps the deployment's base URL when using the deployment's key", () => {
    const resolved = anthropic(resolveAi(row(), null, ROUTED, "assistant"));
    expect(resolved.baseUrl).toBe("https://gateway.example/anthropic");
  });

  it("works on an unconfigured deployment when the tenant brought a key", () => {
    // A deployment with no key of its own is still usable by any tenant that
    // supplies one — otherwise BYO would only work where it was least needed.
    const resolved = resolveAi(row({ hasKey: true }), "org-key", UNCONFIGURED, "assistant");
    expect(resolved.ok).toBe(true);
    if (resolved.ok) expect(resolved.keySource).toBe("org");
  });

  it("reports an unreadable stored key as unreadable, not as absent", () => {
    // `hasKey` and the plaintext are passed separately precisely so this case
    // is distinguishable: a key sealed under a rotated ERWEB_CREDENTIAL_KEY
    // must not be reported as "this deployment has no key".
    const resolved = resolveAi(row({ hasKey: true }), null, UNCONFIGURED, "assistant");
    expect(resolved.ok).toBe(false);
    if (!resolved.ok) expect(resolved.reason).toContain("could not be read");
  });

  it("falls back to the deployment key when the tenant's cannot be read", () => {
    // A decrypt failure degrades to the deployment key rather than to an
    // outage: the tenant keeps working while an operator investigates.
    const resolved = resolveAi(row({ hasKey: true }), null, ROUTED, "assistant");
    expect(resolved.ok).toBe(true);
    if (resolved.ok) expect(resolved.keySource).toBe("deployment");
  });

  it("treats an empty-string key as no key", () => {
    const resolved = resolveAi(row({ hasKey: true }), "", ROUTED, "assistant");
    expect(resolved.ok).toBe(true);
    if (resolved.ok) expect(resolved.keySource).toBe("deployment");
  });
});

describe("which model answers", () => {
  it("uses each surface's own deployment default when the tenant sets none", () => {
    // The two defaults stay separate in env so a Bedrock cutover can move one
    // surface at a time; only a tenant override collapses them.
    const assistant = resolveAi(row(), null, ROUTED, "assistant");
    const enrich = resolveAi(row(), null, ROUTED, "enrich");
    expect(assistant.ok && assistant.model).toBe("claude-opus-5");
    expect(enrich.ok && enrich.model).toBe("claude-haiku-4-5-20251001");
  });

  it("applies a tenant override to BOTH surfaces", () => {
    const over = row({ model: "claude-sonnet-5" });
    const assistant = resolveAi(over, null, ROUTED, "assistant");
    const enrich = resolveAi(over, null, ROUTED, "enrich");
    expect(assistant.ok && assistant.model).toBe("claude-sonnet-5");
    expect(enrich.ok && enrich.model).toBe("claude-sonnet-5");
  });

  it("overrides the model independently of whose key pays", () => {
    const resolved = resolveAi(
      row({ model: "claude-sonnet-5", hasKey: true }),
      "org-key",
      ROUTED,
      "enrich",
    );
    expect(resolved.ok).toBe(true);
    if (resolved.ok) {
      expect(resolved.model).toBe("claude-sonnet-5");
      expect(resolved.keySource).toBe("org");
    }
  });
});

describe("a Bedrock deployment (#1812)", () => {
  it("needs no key: the deployment path is Bedrock in its region, on its own profile", () => {
    expect(resolveAi(null, null, BEDROCK, "assistant")).toEqual({
      ok: true,
      provider: "bedrock",
      awsRegion: "us-east-2",
      model: "us.anthropic.claude-opus-5-5",
      keySource: "deployment",
    });
    const enrich = resolveAi(row(), null, BEDROCK, "enrich");
    expect(enrich.ok && enrich.model).toBe("us.anthropic.claude-sonnet-5-5");
  });

  it("invokes its own profile, not an org's first-party model id", () => {
    // `claude-sonnet-5` is not a name Bedrock knows; the deployment pays, and
    // its profile is what its IAM grant and model access cover.
    const resolved = resolveAi(row({ model: "claude-sonnet-5" }), null, BEDROCK, "assistant");
    expect(resolved.ok && resolved.provider).toBe("bedrock");
    expect(resolved.ok && resolved.model).toBe("us.anthropic.claude-opus-5-5");
  });

  it("sends an org's own key to the Anthropic API, with the org's model", () => {
    const resolved = anthropic(
      resolveAi(row({ hasKey: true, model: "claude-sonnet-5" }), "org-key", BEDROCK, "assistant"),
    );
    expect(resolved).toEqual({
      ok: true,
      provider: "anthropic",
      apiKey: "org-key",
      baseUrl: undefined,
      model: "claude-sonnet-5",
      keySource: "org",
    });
  });

  it("names the missing region, not a key, when it cannot run", () => {
    const resolved = resolveAi(null, null, { ...BEDROCK, awsRegion: undefined }, "assistant");
    expect(resolved.ok).toBe(false);
    if (!resolved.ok) {
      expect(resolved.reason).toContain("AWS_REGION");
      expect(resolved.reason).not.toContain("ANTHROPIC_API_KEY");
      expect(resolved.reason).toContain("deployment");
    }
  });

  it("still lets the off switch win", () => {
    const resolved = resolveAi(row({ enabled: false }), null, BEDROCK, "assistant");
    expect(resolved.ok).toBe(false);
    if (!resolved.ok) expect(resolved.reason).toContain("switched off");
  });

  it("falls back to the deployment when the tenant's stored key cannot be read", () => {
    // On Bedrock the deployment can pay, so a key that will not open falls back
    // to it, exactly as on a first-party deployment with a key.
    const resolved = resolveAi(row({ hasKey: true }), null, BEDROCK, "assistant");
    expect(resolved.ok && resolved.provider).toBe("bedrock");
    expect(resolved.ok && resolved.keySource).toBe("deployment");
  });
});
