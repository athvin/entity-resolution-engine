// @vitest-environment node
import { afterEach, describe, expect, it, vi } from "vitest";

/**
 * The deployment's provider as the environment states it (#1812).
 *
 * `env()` parses once and caches for the process, so each case imports a fresh
 * module graph after setting the variables it means to test.
 */

const SAVED = { ...process.env };

/** The variables each case states for itself, so none leaks in from the host. */
const STATED = new Set([
  "ERWEB_AI_PROVIDER",
  "AWS_REGION",
  "ANTHROPIC_API_KEY",
  "ANTHROPIC_BASE_URL",
  "ERWEB_ASSISTANT_MODEL",
  "ERWEB_ENRICH_MODEL",
]);

async function deploymentWith(vars: Record<string, string>) {
  process.env = {
    ...SAVED,
    ERWEB_DATABASE_URL: "pglite://memory",
    ERWEB_SESSION_SECRET: "test-session-secret-test-session-secret",
    ERWEB_CREDENTIAL_KEY: "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=",
    ERSERVER_OPERATOR_TOKEN: "test-operator-token",
  };
  // Assigning `undefined` would store the string "undefined": remove instead.
  for (const name of STATED) Reflect.deleteProperty(process.env, name);
  Object.assign(process.env, vars);
  vi.resetModules();
  const { aiDeployment } = await import("@/lib/ai/config");
  return aiDeployment();
}

afterEach(() => {
  process.env = { ...SAVED };
  vi.resetModules();
});

describe("aiDeployment", () => {
  it("is the first-party API, as before, when nothing names a provider", async () => {
    expect(await deploymentWith({ ANTHROPIC_API_KEY: "sk-ant-deployment" })).toEqual({
      provider: "anthropic",
      apiKey: "sk-ant-deployment",
      baseUrl: undefined,
      awsRegion: undefined,
      assistantModel: "claude-opus-5",
      enrichModel: "claude-opus-5",
    });
  });

  it("reads Bedrock, its region and its profile ids, whatever the case", async () => {
    expect(
      await deploymentWith({
        ERWEB_AI_PROVIDER: " Bedrock ",
        AWS_REGION: "us-east-2",
        ERWEB_ENRICH_MODEL: "us.anthropic.claude-sonnet-5-5",
      }),
    ).toEqual({
      provider: "bedrock",
      apiKey: undefined,
      baseUrl: undefined,
      awsRegion: "us-east-2",
      // Unset, the assistant takes Bedrock's own default, not a first-party id.
      assistantModel: "us.anthropic.claude-opus-5-5",
      enrichModel: "us.anthropic.claude-sonnet-5-5",
    });
  });

  it("treats an empty provider as unset", async () => {
    expect((await deploymentWith({ ERWEB_AI_PROVIDER: "" })).provider).toBe("anthropic");
  });

  it("refuses a provider it does not know, loudly", async () => {
    await expect(deploymentWith({ ERWEB_AI_PROVIDER: "vertex" })).rejects.toThrow(
      /ERWEB_AI_PROVIDER/,
    );
  });
});
