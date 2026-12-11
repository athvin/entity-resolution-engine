import { NextResponse } from "next/server";
import { z } from "zod";

import { BffFailure, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

function upstream(
  org: string,
  ds: string,
  bindingId: string,
): `/v1/orgs/${string}/datasets/${string}/bindings/${string}` {
  return `/v1/orgs/${org}/datasets/${ds}/bindings/${encodeURIComponent(bindingId)}`;
}

/**
 * What may change on a binding: the fields er-server's `BindingPatchIn`
 * takes. The connection, the direction and the source are the binding's
 * identity — a different one is a new binding — so they are not accepted.
 */
const patchSchema = z
  .object({
    read: z.record(z.string(), z.union([z.string(), z.boolean()])).optional(),
    cadence: z.string().trim().min(1).optional(),
    result_kinds: z.array(z.string().min(1)).min(1).optional(),
    format: z.string().min(1).optional(),
    trigger: z.string().trim().min(1).optional(),
    path_template: z.string().optional(),
  })
  .strict();

export async function PATCH(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string; bindingId: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds, bindingId } = await params;
    const access = await requireDatasetAccess(org, ds, "admin");
    const parsed = patchSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) {
      throw new BffFailure(
        422,
        "validation",
        "a binding's read spec, cadence or delivery settings; its connection, direction and source are fixed",
      );
    }
    const updated = await forward(access, upstream(org, ds, bindingId), {
      method: "PATCH",
      role: "admin",
      body: parsed.data,
    });
    return NextResponse.json(updated);
  });
}

/** Remove a binding; a source's cadence schedule goes with it, on er-server. */
export async function DELETE(
  _request: Request,
  { params }: { params: Promise<{ org: string; ds: string; bindingId: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds, bindingId } = await params;
    const access = await requireDatasetAccess(org, ds, "admin");
    const result = await forward(access, upstream(org, ds, bindingId), {
      method: "DELETE",
      role: "admin",
    });
    return NextResponse.json(result);
  });
}
