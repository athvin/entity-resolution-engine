import type { NextRequest, NextResponse } from "next/server";

import { notFound } from "@/lib/auth/sso-response";
import { startWithRust, usesFixtureProvider } from "@/lib/bff/sso";

/** Send the chosen provider the registered callback and set its HTTP-only attempt cookie. */
export async function GET(
  request: NextRequest,
  { params }: { params: Promise<{ provider: string }> },
): Promise<NextResponse> {
  const id = (await params).provider;
  if (!/^[a-z0-9]+$/.test(id)) return notFound();
  if (usesFixtureProvider()) {
    const { startFixture } = await import("@/lib/db/pglite-sso");
    return startFixture(id, request.nextUrl.searchParams);
  }
  return startWithRust({ id }, request.nextUrl.searchParams);
}
