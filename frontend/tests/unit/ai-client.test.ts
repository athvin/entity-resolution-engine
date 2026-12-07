// @vitest-environment node
//
// Node, not jsdom: the Bedrock client signs with SigV4 over Node's crypto and
// reads its credentials through the AWS Node provider chain.
import { AnthropicBedrock } from "@anthropic-ai/bedrock-sdk";
import Anthropic from "@anthropic-ai/sdk";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { modelClient } from "@/lib/ai/client";
import type { AiResolved } from "@/lib/ai/resolve";

/**
 * Which client a resolved configuration calls through, and what it sends
 * (#1812).
 *
 * The rule that matters is the credential's: an Anthropic key — the org's or
 * the deployment's — goes to the first-party API, and a Bedrock deployment
 * signs with the pod's AWS identity and holds no key at all. A mix-up is an
 * upstream 401 or 403 that names nothing about the tenant. The wire is
 * checked through a stubbed `fetch`, so no request leaves the process.
 */

const BEDROCK: AiResolved = {
  ok: true,
  provider: "bedrock",
  awsRegion: "us-east-2",
  model: "us.anthropic.claude-opus-5-5",
  keySource: "deployment",
};

const ANSWER = {
  id: "msg_bdrk_test",
  type: "message",
  role: "assistant",
  model: "claude-opus-5-5",
  content: [{ type: "text", text: "pong" }],
  stop_reason: "end_turn",
  stop_details: null,
  usage: { input_tokens: 3, output_tokens: 1 },
};

interface Sent {
  url: string;
  headers: Headers;
  body: Record<string, unknown>;
}

function stubFetch(): Sent[] {
  const sent: Sent[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const url = input instanceof Request ? input.url : String(input);
      const body = typeof init?.body === "string" ? (JSON.parse(init.body) as object) : {};
      sent.push({
        url,
        headers: new Headers(init?.headers),
        body: body as Record<string, unknown>,
      });
      return Promise.resolve(
        new Response(JSON.stringify(ANSWER), {
          status: 200,
          headers: { "content-type": "application/json" },
        }),
      );
    }),
  );
  return sent;
}

const SAVED = { ...process.env };

beforeEach(() => {
  // Fixture credentials for the Node chain's first link (the environment),
  // standing in for the pod's Pod Identity credentials.
  process.env.AWS_ACCESS_KEY_ID = "AKIDFIXTURE";
  process.env.AWS_SECRET_ACCESS_KEY = "fixture-secret";
  delete process.env.AWS_SESSION_TOKEN;
  delete process.env.AWS_PROFILE;
  delete process.env.AWS_BEARER_TOKEN_BEDROCK;
  delete process.env.ANTHROPIC_BEDROCK_BASE_URL;
});

afterEach(() => {
  vi.unstubAllGlobals();
  process.env = { ...SAVED };
});

describe("the client follows the credential", () => {
  it("builds the Bedrock client for a Bedrock deployment, in its region", () => {
    const client = modelClient(BEDROCK);
    if (!(client instanceof AnthropicBedrock)) throw new Error("not the Bedrock client");
    expect(client.awsRegion).toBe("us-east-2");
  });

  it("builds the first-party client for a key, at the deployment's base URL", () => {
    const client = modelClient({
      ok: true,
      provider: "anthropic",
      apiKey: "sk-ant-deployment",
      baseUrl: "https://gateway.example/anthropic",
      model: "claude-opus-5",
      keySource: "deployment",
    });
    expect(client).not.toBeInstanceOf(AnthropicBedrock);
    if (!(client instanceof Anthropic)) throw new Error("not the first-party client");
    expect(client.baseURL).toBe("https://gateway.example/anthropic");
  });

  it("sends an org's key to the public API", () => {
    const client = modelClient({
      ok: true,
      provider: "anthropic",
      apiKey: "sk-ant-org",
      baseUrl: undefined,
      model: "claude-sonnet-5",
      keySource: "org",
    });
    if (!(client instanceof Anthropic)) throw new Error("not the first-party client");
    expect(client.baseURL).toBe("https://api.anthropic.com");
  });
});

describe("what a Bedrock call sends", () => {
  it("is InvokeModel on the profile, SigV4-signed, with no key and no model in the body", async () => {
    const sent = stubFetch();
    const message = await modelClient(BEDROCK).messages.create({
      model: BEDROCK.model,
      max_tokens: 1,
      messages: [{ role: "user", content: "ping" }],
    });
    expect(message.content[0]).toEqual({ type: "text", text: "pong" });

    expect(sent).toHaveLength(1);
    const [request] = sent;
    expect(request?.url).toBe(
      "https://bedrock-runtime.us-east-2.amazonaws.com/model/us.anthropic.claude-opus-5-5/invoke",
    );
    const authorization = request?.headers.get("authorization") ?? "";
    expect(authorization).toMatch(/^AWS4-HMAC-SHA256 Credential=AKIDFIXTURE\//);
    expect(authorization).toContain("/us-east-2/bedrock/aws4_request");
    expect(request?.headers.get("x-api-key")).toBeNull();
    expect(request?.body.model).toBeUndefined();
    expect(typeof request?.body.anthropic_version).toBe("string");
    expect(request?.body.max_tokens).toBe(1);
  });

  it("stays on SigV4 even when a Bedrock bearer token is in the environment", async () => {
    process.env.AWS_BEARER_TOKEN_BEDROCK = "bearer-token-not-to-be-used";
    const sent = stubFetch();
    await modelClient(BEDROCK).messages.create({
      model: BEDROCK.model,
      max_tokens: 1,
      messages: [{ role: "user", content: "ping" }],
    });
    const authorization = sent[0]?.headers.get("authorization") ?? "";
    expect(authorization).toMatch(/^AWS4-HMAC-SHA256 /);
    expect(authorization).not.toContain("bearer-token-not-to-be-used");
  });
});
