import { NextResponse } from "next/server";

import { requireSuperAdmin } from "@/lib/bff/admin";
import { csvFilename } from "@/lib/bff/csv";
import { BffFailure, respond } from "@/lib/bff/proxy";
import { exportSignups } from "@/lib/bff/signups";
import { parseSignupFilter } from "@/lib/domain/signups";

/**
 * `GET /api/admin/signups/export?from=&to=&provider=&opted_in=1` — the
 * filtered sign-ups as CSV (#1846).
 *
 * Staff only, by `requireSuperAdmin()` here, and never while impersonating.
 * Every export writes an audit row — who, when, the filter and the row count —
 * before the file is served (`exportSignups`). The cells are formula-guarded
 * by the shared CSV helpers.
 */
export async function GET(request: Request): Promise<NextResponse> {
  return respond(async () => {
    const identity = await requireSuperAdmin();
    if (identity.impersonating) throw new BffFailure(404, "not_found", "not found");
    const filter = parseSignupFilter(new URL(request.url).searchParams);
    const { csv } = await exportSignups(identity, filter);
    const stamp = new Date().toISOString().slice(0, 10);
    return new NextResponse(csv, {
      headers: {
        "content-type": "text/csv; charset=utf-8",
        "content-disposition": `attachment; filename="${csvFilename(`signups-${stamp}`)}.csv"`,
        "cache-control": "no-store",
      },
    });
  });
}
