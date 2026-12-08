import { NextResponse } from "next/server";
import { z } from "zod";

import {
  readMarketingChoice,
  setMarketingChoice,
  type MarketingChoice,
} from "@/lib/auth/marketing-consent";
import { BffFailure, requireIdentity, respond } from "@/lib/bff/proxy";

/**
 * Your own email choices, for Settings → Profile (#1847).
 *
 *   GET /api/me/email-preferences  → { product_updates, since }
 *   PUT /api/me/email-preferences  ← { product_updates: boolean }
 *
 * Opt-in and withdrawal are the same choice through the same route, so one
 * is never easier than the other. Keyed by the session's user id: there is
 * nobody else's row to reach. Every change is audited with the change
 * (`setMarketingChoice`), and a PUT that changes nothing writes nothing.
 *
 * An impersonating session may not change it: viewing as a tenant is not the
 * person giving or withdrawing consent.
 */

function body(choice: MarketingChoice) {
  return { product_updates: choice.optedIn, since: choice.since?.toISOString() ?? null };
}

export async function GET(): Promise<NextResponse> {
  return respond(async () => {
    const identity = await requireIdentity();
    return NextResponse.json(body(await readMarketingChoice(identity.user.id)));
  });
}

const choiceSchema = z.object({ product_updates: z.boolean() });

export async function PUT(request: Request): Promise<NextResponse> {
  return respond(async () => {
    const identity = await requireIdentity();
    if (identity.impersonating) {
      throw new BffFailure(
        403,
        "forbidden",
        "email choices are not changed while viewing as a tenant",
      );
    }
    const parsed = choiceSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) throw new BffFailure(422, "validation", "product_updates is required");
    const choice = await setMarketingChoice(
      {
        userId: identity.user.id,
        actingRole: identity.user.isSuperAdmin ? "super_admin" : "user",
        sessionId: identity.sessionId,
      },
      parsed.data.product_updates,
      "settings",
    );
    return NextResponse.json(body(choice));
  });
}
