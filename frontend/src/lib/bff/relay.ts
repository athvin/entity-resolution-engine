import "server-only";

import { env } from "@/lib/env";

import { upstreamFetch } from "./upstream";

/**
 * The BFF's path for account email: erserver's operator relay (`POST /v1/email`).
 *
 * The control plane handles the transport. Callers can still provide an
 * invite link to copy or return an enumeration-safe password-reset response
 * if delivery fails.
 */
export async function relayEmail(message: {
  to: string;
  template: string;
  params: Record<string, unknown>;
  org?: string;
}): Promise<boolean> {
  try {
    const response = await upstreamFetch({
      path: "/v1/email",
      method: "POST",
      authorization: `Bearer ${env().ERSERVER_OPERATOR_TOKEN}`,
      json: message,
      // No `actingUser`: the relay is the platform sending on its own behalf,
      // and `message.to` is the recipient rather than an acting person.
    });
    return response.ok;
  } catch {
    return false;
  }
}
