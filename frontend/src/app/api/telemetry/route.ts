import { NextResponse } from "next/server";

import { requireIdentity, respond } from "@/lib/bff/proxy";
import { type UiAction, isUiAction } from "@/lib/telemetry/actions";
import { isAcceptableTraceparent } from "@/lib/telemetry/traceparent";

import { allowsAnalytics } from "@/lib/site/privacy-choices";

/** A beacon is a few hundred bytes per interaction; this is slack, not a budget. */
const MAX_BYTES = 64 * 1024;

/** One batch cannot describe more clicks than the browser's own queue holds. */
const MAX_INTERACTIONS = 200;

/** How an action was invoked. A closed set, like the action itself. */
const SOURCES = new Set(["click", "keyboard", "page-load"]);

interface Accepted {
  traceparent: string;
  action: UiAction;
  source: string;
  at: number;
}

/**
 * Keep only what is both recognised and safe.
 *
 * Returns the accepted interactions; anything malformed is dropped silently
 * rather than 400'd. A beacon has no one to report an error to — the page may
 * already be gone — so rejecting the batch would lose the good entries with the
 * bad.
 */
function accept(body: unknown): Accepted[] {
  if (typeof body !== "object" || body === null) return [];
  const raw = (body as { interactions?: unknown }).interactions;
  if (!Array.isArray(raw)) return [];

  return raw.slice(0, MAX_INTERACTIONS).flatMap((entry): Accepted[] => {
    if (typeof entry !== "object" || entry === null) return [];
    const { traceparent, action, source, at } = entry as Record<string, unknown>;
    if (typeof traceparent !== "string" || !isAcceptableTraceparent(traceparent)) return [];
    // The action must be a DECLARED member, not merely a short string. This is
    // the server-side half of the vocabulary and it is not redundant with
    // `scripts/check-er-actions.mjs`: the gate constrains the markup in this
    // repo, while this constrains what a browser can post. Truncating an
    // arbitrary string to 64 characters — which is what this did before —
    // would happily record `member-remove-alice@acme.com` if anything ever
    // sent it.
    if (typeof action !== "string" || !isUiAction(action)) return [];
    return [
      {
        traceparent,
        action,
        source: typeof source === "string" && SOURCES.has(source) ? source : "unknown",
        at: typeof at === "number" && Number.isFinite(at) ? at : Date.now(),
      },
    ];
  });
}

export async function POST(request: Request): Promise<NextResponse> {
  return respond(async () => {
    await requireIdentity();
    if (!allowsAnalytics(request.headers.get("cookie") ?? "")) {
      return new NextResponse(null, { status: 204 });
    }

    const length = Number(request.headers.get("content-length") ?? "0");
    if (length > MAX_BYTES) return new NextResponse(null, { status: 413 });

    let body: unknown;
    try {
      body = await request.json();
    } catch {
      return new NextResponse(null, { status: 204 });
    }

    const interactions = accept(body);
    const reportedDropped = (body as { dropped?: unknown } | null)?.dropped;
    const dropped = typeof reportedDropped === "number" ? reportedDropped : 0;

    if (interactions.length === 0 && dropped === 0) {
      return new NextResponse(null, { status: 204 });
    }

    // A trace ID joins these events to a request without duplicating account identifiers.
    console.info(
      JSON.stringify({
        msg: "ui.interactions",
        dropped,
        interactions: interactions.map((i) => ({
          traceparent: i.traceparent,
          "er.action": i.action,
          "er.action.source": i.source,
          at: i.at,
        })),
      }),
    );

    return new NextResponse(null, { status: 204 });
  });
}
