import { NextResponse } from "next/server";
import { issueApprovedDemoInvite } from "@/lib/bff/demo-invite";
import { respond } from "@/lib/bff/proxy";

export async function POST(request: Request): Promise<NextResponse> {
  return respond(async () =>
    NextResponse.json(await issueApprovedDemoInvite(request), {
      headers: { "Cache-Control": "no-store" },
    }),
  );
}
