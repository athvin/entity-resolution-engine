import { NextResponse } from "next/server";
import { parse, stringify } from "yaml";

import { resolveAiConfig } from "@/lib/ai/config";
import { BffFailure, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";

/** er-server's proposal (`POST …/config/starter`, #1717). */
interface ServerProposal {
  drafted: boolean;
  yaml: string | null;
  summary: string;
  model: string;
}

/**
 * Propose a starting matching config (V8b).
 *
 * **Admin, and it never publishes** — identical to V7's authoring route, and
 * for the same reason: the model's output becomes a draft version exactly as
 * the studio's own editor would create one, so publishing stays a separate act
 * on a diff a human has read.
 *
 * **The model call is er-server's** (#1717): `POST …/config/starter` sends the
 * model only the attribute NAMES the published config's sources map, and
 * returns a fragment of `blocking`, `comparisons` and `thresholds` it has
 * checked names only those attributes; the call is metered (`config_author`).
 * An own-key org's sealed key is handed over for the request (`aiKey`).
 *
 * The proposal is MERGED over the published config rather than replacing it.
 * A starter that returned only its three blocks would, as a whole document,
 * delete `sources` and `storage` — which is why er-server refuses a proposal
 * containing them and this route supplies the rest itself.
 */
export async function POST(
  _request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "admin");

    const ai = await resolveAiConfig(access, "assistant");
    if (!ai.ok) {
      throw new BffFailure(503, "internal", `starter configs are unavailable: ${ai.reason}`);
    }

    const proposal = await forward(access, `/v1/orgs/${org}/datasets/${ds}/config/starter`, {
      method: "POST",
      role: "admin",
      aiKey: ai.keySource === "org" ? ai.apiKey : undefined,
    });
    if (!proposal.drafted || proposal.yaml === null) {
      throw new BffFailure(502, "internal", "the model did not return a usable starter");
    }

    const current = await forward<`/v1/orgs/${string}/datasets/${string}/config`>(
      access,
      `/v1/orgs/${org}/datasets/${ds}/config`,
    );
    const currentYaml = typeof current.yaml === "string" ? current.yaml : "";
    const created = await forward(access, `/v1/orgs/${org}/datasets/${ds}/config/versions`, {
      method: "POST",
      role: "admin",
      body: { yaml: mergeBlocks(currentYaml, proposal.yaml) },
    });
    return NextResponse.json({ summary: proposal.summary, version: created }, { status: 201 });
  });
}

/**
 * Replace the proposed top-level blocks in the live config, leaving the rest.
 *
 * Done through the YAML document API rather than string surgery, because the
 * blocks being replaced are multi-line and nested — the line-based approach
 * that works for a scalar silently truncates a mapping at its first blank line,
 * which is the same trap `extractBlock` documents.
 */
function mergeBlocks(currentYaml: string, proposedYaml: string): string {
  const base = parse(currentYaml) as Record<string, unknown>;
  const proposed = parse(proposedYaml) as Record<string, unknown>;
  return stringify({ ...base, ...proposed });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    config_starter: [`post /v1/orgs/${string}/datasets/${string}/config/starter`, ServerProposal];
  }
}
