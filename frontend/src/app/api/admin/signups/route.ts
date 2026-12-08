import { NextResponse } from "next/server";

import { requireSuperAdmin } from "@/lib/bff/admin";
import { BffFailure, respond } from "@/lib/bff/proxy";
import { listSignups, signupProviders } from "@/lib/bff/signups";
import {
  parsePage,
  parseSignupFilter,
  SIGNUPS_PAGE_SIZE,
  type SignupsPage,
} from "@/lib/domain/signups";

/**
 * `GET /api/admin/signups?from=&to=&provider=&opted_in=1&page=` — the staff
 * Sign-ups view (#1846): every account, newest first, one page at a time.
 *
 * Staff only. `requireSuperAdmin()` is the guard, explicitly here: a
 * non-operator gets the console's 404, which says nothing about the route.
 * An impersonating session is refused too — while viewing as a tenant, the
 * operator IS the tenant, and a list of everyone's email is not the tenant's.
 */
export async function GET(request: Request): Promise<NextResponse> {
  return respond(async () => {
    const identity = await requireSuperAdmin();
    if (identity.impersonating) throw new BffFailure(404, "not_found", "not found");
    const params = new URL(request.url).searchParams;
    const filter = parseSignupFilter(params);
    const page = parsePage(params);
    const [{ rows, total }, providers] = await Promise.all([
      listSignups(filter, { limit: SIGNUPS_PAGE_SIZE, offset: (page - 1) * SIGNUPS_PAGE_SIZE }),
      signupProviders(),
    ]);
    const body: SignupsPage = { rows, total, page, page_size: SIGNUPS_PAGE_SIZE, providers };
    return NextResponse.json(body, { headers: { "cache-control": "no-store" } });
  });
}
