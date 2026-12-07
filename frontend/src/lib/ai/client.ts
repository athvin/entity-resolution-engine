import "server-only";
import Anthropic from "@anthropic-ai/sdk";
import { AnthropicBedrock } from "@anthropic-ai/bedrock-sdk";

import type { AiResolved } from "./resolve";

/**
 * What a route calls a model through: the Messages resource's create and
 * stream, which the first-party client and the Bedrock client share. Bedrock's
 * client has no `batches` or `countTokens`, so a route that reached for either
 * would not type-check here rather than fail on one provider only.
 */
export interface ModelClient {
  messages: Pick<Anthropic.Messages, "create" | "stream">;
}

/**
 * The client for one resolved configuration (#1812).
 *
 * - **An org's own key, or the deployment's key**: the first-party SDK, at the
 *   deployment's base URL only when the key is the deployment's (`resolveAi`
 *   already dropped it for an org key).
 * - **Bedrock**: `AnthropicBedrock`, signed with the pod's AWS credentials
 *   from the Node default chain — in a pod, EKS Pod Identity's container
 *   provider. `apiKey: null` keeps it on SigV4 even if a Bedrock bearer token
 *   (`AWS_BEARER_TOKEN_BEDROCK`) is ever present in the environment: the pod's
 *   identity is the credential this deployment chose.
 *
 * The credential never leaves this process; the browser sees only the route's
 * response.
 */
export function modelClient(ai: AiResolved): ModelClient {
  if (ai.provider === "bedrock") {
    return new AnthropicBedrock({ awsRegion: ai.awsRegion, apiKey: null });
  }
  return new Anthropic({ apiKey: ai.apiKey, ...(ai.baseUrl ? { baseURL: ai.baseUrl } : {}) });
}
