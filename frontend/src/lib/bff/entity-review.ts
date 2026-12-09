import "server-only";

import { cookies } from "next/headers";
import { NextResponse } from "next/server";

import { SESSION_COOKIE } from "@/lib/auth/constants";
import type { BffErrorCode } from "@/lib/bff/errors";
import { BffFailure } from "@/lib/bff/proxy";
import { upstreamFetch } from "@/lib/bff/upstream";

const failureCode: Partial<Record<number, BffErrorCode>> = {
  400: "validation",
  401: "unauthorized",
  403: "forbidden",
  404: "not_found",
  409: "conflict",
  413: "payload_too_large",
  415: "validation",
  422: "validation",
  503: "lake_unavailable",
};

/** Relay an authorized entity review request using the actual browser session. */
export async function forwardEntityReview(
  request: Request,
  path: string,
  operation: "split" | "merge",
): Promise<NextResponse> {
  const token = (await cookies()).get(SESSION_COOKIE)?.value;
  if (!token) throw new BffFailure(401, "unauthorized", "sign in to continue");

  if (request.headers.get("content-type")?.split(";")[0]?.trim() !== "application/json") {
    throw new BffFailure(415, "validation", `send a JSON ${operation} request`);
  }
  let body: unknown;
  try {
    body = await request.json();
  } catch {
    throw new BffFailure(422, "validation", `send a valid JSON ${operation} request`);
  }
  const upstream = await upstreamFetch({
    path,
    authorization: `Session ${token}`,
    method: "POST",
    json: body,
  });
  if (!upstream.ok) {
    const problem: unknown = await upstream.json().catch(() => null);
    const message =
      typeof problem === "object" && problem !== null
        ? "detail" in problem
          ? problem.detail
          : "message" in problem
            ? problem.message
            : undefined
        : undefined;
    throw new BffFailure(
      upstream.status,
      failureCode[upstream.status] ?? "internal",
      typeof message === "string" ? message : `could not prepare or confirm the ${operation}`,
    );
  }
  return new NextResponse(upstream.body, {
    status: upstream.status,
    headers: { "content-type": "application/json", "cache-control": "no-store" },
  });
}
