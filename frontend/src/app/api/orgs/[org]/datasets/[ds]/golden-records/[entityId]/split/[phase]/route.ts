import type { NextResponse } from "next/server";

import { forwardEntityReview } from "@/lib/bff/entity-review";
import { BffFailure, requireDatasetAccess, respond } from "@/lib/bff/proxy";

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
    return forwardEntityReview(
      request,
      `/internal/web/orgs/${org}/datasets/${ds}/entities/${encodeURIComponent(entityId)}/split/${phase}`,
      "split",
    );
  });
}
