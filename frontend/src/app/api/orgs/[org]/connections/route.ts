import { NextResponse } from "next/server";
import { z } from "zod";

import { BffFailure, forward, requireOrgAccess, respond } from "@/lib/bff/proxy";

/**
 * The org's connections (#1604), every provider, without credentials: the
 * Connections page lists them, the Pipeline offers them to a dataset, and the
 * Schedules screen's pull picker names its Salesforce ones.
 *
 * Org-level rather than dataset-level because a connection is an org fact:
 * one bucket or one Salesforce org can feed several datasets. The index
 * answers a bare array (`envelopes.json`: `bare`).
 */
export async function GET(
  _request: Request,
  { params }: { params: Promise<{ org: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org } = await params;
    const access = await requireOrgAccess(org, "viewer");
    const connections = await forward<unknown[]>(access, `/v1/orgs/${org}/connections`);
    return NextResponse.json(connections);
  });
}

const directions = z.array(z.enum(["ingress", "egress"])).min(1);

/**
 * The two shapes this surface registers. Strict, so nothing the form did not
 * mean to send reaches er-server — and `provider` is required, because
 * without it er-server reads the body as the pre-#1604 Salesforce
 * registration and answers in that older shape, which has no directions.
 *
 * Only presence is checked here. A bucket name, a region, a role ARN and an
 * https My Domain are er-server's to judge (it also runs the URL through the
 * outbound guard), and its 422 names the field; a weaker copy of those checks
 * here would only disagree with it.
 */
const createSchema = z.discriminatedUnion("provider", [
  z
    .object({
      provider: z.literal("s3"),
      name: z.string().trim().min(1),
      display_name: z.string().optional(),
      directions,
      settings: z
        .object({
          bucket: z.string().trim().min(1),
          prefix: z.string().optional(),
          region: z.string().trim().min(1),
          role_arn: z.string().trim().min(1),
        })
        .strict(),
    })
    .strict(),
  z
    .object({
      provider: z.literal("salesforce"),
      name: z.string().trim().min(1),
      display_name: z.string().optional(),
      directions,
      instance_url: z.string().trim().min(1),
      client_id: z.string().trim().min(1),
      // Forwarded once and never returned by any endpoint, this one included.
      client_secret: z.string().trim().min(1),
    })
    .strict(),
]);

export async function POST(
  request: Request,
  { params }: { params: Promise<{ org: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org } = await params;
    const access = await requireOrgAccess(org, "admin");
    const parsed = createSchema.safeParse(await request.json().catch(() => null));
    if (!parsed.success) {
      throw new BffFailure(
        422,
        "validation",
        "a connection needs a provider (s3 or salesforce), a name, at least one direction and that provider's settings",
      );
    }
    const created = await forward<unknown>(access, `/v1/orgs/${org}/connections`, {
      method: "POST",
      role: "admin",
      body: parsed.data,
    });
    return NextResponse.json(created, { status: 201 });
  });
}
