import { cookies } from "next/headers";
import { NextResponse } from "next/server";

import { SESSION_COOKIE } from "@/lib/auth/constants";
import type { BffErrorCode } from "@/lib/bff/errors";
import { BffFailure, requireDatasetAccess, respond } from "@/lib/bff/proxy";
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

export function POST(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string; entityId: string; phase: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds, entityId, phase } = await params;
    const site = request.headers.get("sec-fetch-site");
    if (site !== null && site !== "same-origin") {
      throw new BffFailure(403, "forbidden", "a same-origin request is required");
    }
    if ((phase !== "preview" && phase !== "confirm") || entityId === "." || entityId === "..") {
      throw new BffFailure(404, "not_found", "not found");
    }

    await requireDatasetAccess(org, ds, "steward");
    const token = (await cookies()).get(SESSION_COOKIE)?.value;
    if (!token) throw new BffFailure(401, "unauthorized", "sign in to continue");

    if (request.headers.get("content-type")?.split(";")[0]?.trim() !== "application/json") {
      throw new BffFailure(415, "validation", "send a JSON split request");
    }
    let body: unknown;
    try {
      body = await request.json();
    } catch {
      throw new BffFailure(422, "validation", "send a valid JSON split request");
    }
    const upstream = await upstreamFetch({
      path: `/internal/web/orgs/${org}/datasets/${ds}/entities/${encodeURIComponent(entityId)}/split/${phase}`,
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
        typeof message === "string" ? message : "could not prepare or confirm the split",
      );
    }
    return new NextResponse(upstream.body, {
      headers: { "content-type": "application/json", "cache-control": "no-store" },
    });
  });
}
