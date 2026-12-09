import { NextResponse } from "next/server";

import type { components } from "@/lib/api/schema";
import { BffFailure, datasetPath, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

export async function POST(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "admin");
    const key = request.headers.get("idempotency-key");
    const contentType = request.headers.get("content-type");
    if (!key) throw new BffFailure(422, "validation", "Idempotency-Key is required");
    if (!contentType || !/^multipart\/form-data\s*;/i.test(contentType) || !request.body) {
      throw new BffFailure(422, "validation", "Send the reviewed mapping and file together.");
    }
    const receipt = await forward<components["schemas"]["SourceActivationReceipt"]>(
      access,
      datasetPath(access, "/source-activations"),
      {
        method: "POST",
        role: "admin",
        idempotencyKey: key,
        streamBody: { body: request.body, contentType },
      },
    );
    return NextResponse.json(receipt, { status: 202 });
  });
}
