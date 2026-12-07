import "server-only";
import { randomUUID } from "node:crypto";
import { verifiedDemoOperator } from "@/lib/auth/demo-operator";
import { and, eq, gt, isNull } from "drizzle-orm";
import { z } from "zod";
import { seal, unseal } from "@/lib/auth/sealed-cookie";
import { db, schema } from "@/lib/db";
import { env } from "@/lib/env";
import { currentRequestContext } from "@/lib/telemetry/context";
import { traceIdOf } from "@/lib/telemetry/traceparent";
import { storePendingInvite } from "./members";
import { BffFailure } from "./proxy";

const workspace = "demo-login";
const purpose = "dupezero.com/demo-login/admin-invite/v1";
const approvalSeconds = 300;
const inviteLifetime = 60 * 60_000;
const recipient = z.email().max(200);
const digest = z.string().regex(/^[a-f0-9]{64}$/);
const claims = z.object({
  requestId: z.uuid(),
  created: z.number().int(),
  email: recipient,
  tokenHash: digest,
});
const command = z.discriminatedUnion("action", [
  z.object({ action: z.literal("prepare"), email: recipient, invite_sha256: digest }).strict(),
  z
    .object({
      action: z.literal("issue"),
      challenge: z.string().min(1).max(1200),
      proof: z.string().min(1).max(16000),
    })
    .strict(),
]);

function denied() {
  return new BffFailure(404, "not_found", "invitation approval unavailable");
}

async function readCommand(request: Request) {
  const reader = request.body?.getReader();
  if (!reader) throw denied();
  const chunks: Uint8Array[] = [];
  let length = 0;
  for (let part = await reader.read(); !part.done; part = await reader.read()) {
    length += part.value.length;
    if (length > 18000) {
      await reader.cancel();
      throw new BffFailure(413, "payload_too_large", "invitation request is too large");
    }
    chunks.push(part.value);
  }
  try {
    return command.parse(JSON.parse(Buffer.concat(chunks).toString("utf8")));
  } catch {
    throw new BffFailure(422, "validation", "invalid invitation request");
  }
}

export async function issueApprovedDemoInvite(request: Request) {
  const roleArn = env().ERWEB_DEMO_INVITE_ROLE_ARN;
  if (!roleArn || env().ERWEB_PUBLIC_BASE_URL !== "https://dupezero.com") throw denied();
  const input = await readCommand(request);
  if (input.action === "prepare") {
    const requestId = randomUUID();
    const challenge = seal(
      purpose,
      {
        requestId,
        created: Date.now(),
        email: input.email.toLowerCase(),
        tokenHash: input.invite_sha256,
      },
      approvalSeconds,
    );
    return { invite_id: requestId, challenge };
  }
  const approval = unseal(purpose, input.challenge, claims);
  if (!approval) throw denied();
  const operator = await verifiedDemoOperator(input.challenge, input.proof, roleArn);
  const database = await db();
  return database
    .transaction(async (tx) => {
      const [org] = await tx
        .select({ id: schema.orgsRegistry.org })
        .from(schema.orgsRegistry)
        .where(eq(schema.orgsRegistry.org, workspace))
        .for("update");
      if (!org) throw new BffFailure(409, "conflict", "demo workspace is unregistered");
      if (Date.now() >= approval.created + approvalSeconds * 1000) throw denied();
      const id = approval.requestId;
      const receipt = await tx
        .insert(schema.audit)
        .values({
          id: `demo-invite:${id}`,
          userId: operator.arn,
          actingOrg: workspace,
          actingRole: "operator",
          action: "member.invite",
          traceId: traceIdOf(currentRequestContext()?.traceparent),
          detail: {
            source: "aws_prodadmin",
            request_id: id,
            sts_request_id: operator.requestId,
            role: "admin",
            email: approval.email,
          },
        })
        .onConflictDoNothing()
        .returning({ id: schema.audit.id });
      if (receipt.length > 0) {
        await storePendingInvite(tx, {
          id,
          org: workspace,
          email: approval.email,
          role: "admin",
          tokenHash: approval.tokenHash,
          invitedBy: operator.arn,
          expiresAt: new Date(approval.created + inviteLifetime),
        });
      }
      const [pending] = await tx
        .select({ expires: schema.invites.expiresAt })
        .from(schema.invites)
        .where(
          and(
            eq(schema.invites.id, id),
            eq(schema.invites.tokenHash, approval.tokenHash),
            isNull(schema.invites.acceptedAt),
            gt(schema.invites.expiresAt, new Date()),
          ),
        );
      if (!pending)
        throw new BffFailure(409, "conflict", "invitation has already been consumed or superseded");
      return { invite_id: id, expires_at: pending.expires.toISOString() };
    })
    .catch((error: unknown) => {
      if (error instanceof BffFailure) throw error;
      console.error(
        JSON.stringify({ event: "demo_invite.record_failed", request_id: approval.requestId }),
      );
      throw new BffFailure(503, "internal", "invitation could not be recorded");
    });
}
