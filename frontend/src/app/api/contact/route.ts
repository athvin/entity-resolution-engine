import { z } from "zod";

import { upstreamFetch } from "@/lib/bff/upstream";
import { env, publicBaseUrl } from "@/lib/env";
import { INFO_EMAIL, SUPPORT_EMAIL } from "@/lib/site/contacts";

const MAX_BYTES = 16_384;
const submission = z.strictObject({
  id: z.uuidv4(),
  topic: z.enum(["general", "support"]),
  name: z.string().trim().min(1).max(120),
  email: z.email().max(254),
  message: z.string().trim().max(2_000),
});

function intakeEnabled(): boolean {
  return process.env.ERWEB_CONTACT_INTAKE_ENABLED === "1";
}

export function GET() {
  return Response.json({ enabled: intakeEnabled() }, { headers: { "Cache-Control": "no-store" } });
}

async function readSubmission(request: Request) {
  const reader = request.body?.getReader();
  if (!reader) return null;
  const decoder = new TextDecoder("utf-8", { fatal: true });
  let bytes = 0;
  let text = "";
  for (let chunk = await reader.read(); !chunk.done; chunk = await reader.read()) {
    bytes += chunk.value.byteLength;
    if (bytes > MAX_BYTES) {
      await reader.cancel();
      return "oversized";
    }
    text += decoder.decode(chunk.value, { stream: true });
  }
  return submission.safeParse(JSON.parse(text + decoder.decode()));
}

export async function POST(request: Request) {
  if (!intakeEnabled()) return new Response(null, { status: 503 });
  const origin = publicBaseUrl() ?? request.url;
  if (request.headers.get("origin") !== new URL(origin).origin) {
    return new Response(null, { status: 403 });
  }
  if (request.headers.get("content-type")?.split(";")[0]?.trim() !== "application/json") {
    return new Response(null, { status: 415 });
  }

  const candidate = await readSubmission(request).catch(() => null);
  if (candidate === "oversized") return new Response(null, { status: 413 });
  if (!candidate?.success) return new Response(null, { status: 422 });

  try {
    const response = await upstreamFetch({
      path: "/v1/email",
      method: "POST",
      authorization: `Bearer ${env().ERSERVER_OPERATOR_TOKEN}`,
      json: {
        to: candidate.data.topic === "support" ? SUPPORT_EMAIL : INFO_EMAIL,
        template: "website_contact",
        params: candidate.data,
      },
    });
    if (response.status === 202) {
      return Response.json({ receipt: candidate.data.id }, { status: 202 });
    }
    if ([409, 422].includes(response.status))
      return new Response(null, { status: response.status });
  } catch {
    // The browser holds onto the draft and receipt ID and can safely retry.
  }
  return new Response(null, { status: 503 });
}
