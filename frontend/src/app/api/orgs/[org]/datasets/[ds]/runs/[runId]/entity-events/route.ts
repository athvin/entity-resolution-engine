import { NextResponse } from "next/server";

import { forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

/** The reconciler's closed set of entity event types (`er-reconcile`). */
const EVENT_TYPES = new Set([
  "created",
  "member_added",
  "member_removed",
  "split",
  "merged",
  "retired",
]);

/**
 * What one run changed: a keyset page of the entity events it emitted
 * (`GET /v1/orgs/{org}/datasets/{ds}/runs/{run_id}/entity-events`), for the
 * run page's "What this run changed" card (#1523).
 *
 * Viewer-readable, as an entity's own history already is on its record page:
 * the same events, read by run instead of by entity. Only three parameters
 * pass through, each checked here rather than forwarded raw: an opaque
 * cursor, a page size the server accepts, and an event type from the closed
 * set the reconciler writes.
 */
export async function GET(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string; runId: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds, runId } = await params;
    const access = await requireDatasetAccess(org, ds, "viewer");
    const incoming = new URL(request.url).searchParams;
    const searchParams = new URLSearchParams();
    const cursor = incoming.get("cursor");
    if (cursor !== null && cursor.length > 0 && cursor.length <= 200) {
      searchParams.set("cursor", cursor);
    }
    const limit = Number(incoming.get("limit"));
    if (Number.isInteger(limit) && limit >= 1 && limit <= 200) {
      searchParams.set("limit", String(limit));
    }
    const eventType = incoming.get("event_type");
    if (eventType !== null && EVENT_TYPES.has(eventType)) {
      searchParams.set("event_type", eventType);
    }
    const page = await forward<unknown>(
      access,
      `/v1/orgs/${org}/datasets/${ds}/runs/${encodeURIComponent(runId)}/entity-events`,
      { role: "viewer", searchParams },
    );
    return NextResponse.json(page);
  });
}
