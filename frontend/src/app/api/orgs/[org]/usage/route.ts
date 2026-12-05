import { NextResponse } from "next/server";

import {
  BffFailure,
  forwardUnlessNotImplemented,
  requireOrgAccess,
  respond,
} from "@/lib/bff/proxy";
import { usageSince, type UsageRow } from "@/lib/usage/record";

/** er-server's AI meter (#1696): its calls, summed per purpose. */
interface ServerAiUsage {
  rows: { purpose: string; calls: number; abstentions: number; tokens: number }[];
}

/** How far back a usage read may look. A year is the longest window anyone
 * reasons about, and an unbounded one is a full-table scan a URL can trigger. */
const MAX_DAYS = 366;
const DEFAULT_DAYS = 30;

/**
 * What this org has consumed (O12b).
 *
 * **Any member may read it.** Usage is not sensitive the way a credential is,
 * and the person who most needs to see "the assistant is burning tokens" is
 * often a steward who cannot change the AI settings — telling them to ask an
 * admin for a number is how a surprising bill becomes a surprising argument.
 *
 * Metering, not billing: no price appears here, because the pricing story is
 * per-run on cheap compute and a figure nobody can reconcile against an invoice
 * is worse than no figure at all.
 */
export async function GET(
  request: Request,
  { params }: { params: Promise<{ org: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org } = await params;
    const access = await requireOrgAccess(org, "viewer");

    const raw = new URL(request.url).searchParams.get("days");
    const days = raw === null ? DEFAULT_DAYS : Number(raw);
    if (!Number.isInteger(days) || days < 1 || days > MAX_DAYS) {
      throw new BffFailure(
        422,
        "validation",
        `days must be an integer from 1 to ${String(MAX_DAYS)}`,
      );
    }

    const since = new Date(Date.now() - days * 24 * 60 * 60 * 1000);
    // One meter (#1696): the model calls er-server makes (AI review jobs,
    // source analysis, survivorship suggestions, recommendations) are metered
    // there; the ones this app still makes are metered here. The panel shows
    // both, each call counted once, under its own kind. An er-server without
    // Postgres has no meter, which is a missing column, not a failure.
    const searchParams = new URLSearchParams({ days: String(days) });
    const [local, server] = await Promise.all([
      usageSince(org, since),
      forwardUnlessNotImplemented<ServerAiUsage>(access, `/v1/orgs/${org}/ai-usage`, {
        searchParams,
      }),
    ]);
    const serverRows: UsageRow[] = (server?.rows ?? []).map((row) => ({
      kind: row.purpose,
      unit: "tokens",
      units: row.tokens,
      events: row.calls,
    }));
    return NextResponse.json({
      days,
      since: since.toISOString(),
      rows: [...local, ...serverRows].sort((a, b) => b.units - a.units),
    });
  });
}
