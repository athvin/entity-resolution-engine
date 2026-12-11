import { NextResponse } from "next/server";

import { csvFilename, csvRow } from "@/lib/bff/csv";
import { BffFailure, forward, requireDatasetAccess, respond } from "@/lib/bff/proxy";
import {
  DEFAULT_MASTER_ELECTION_POLICY,
  isMasterElectionPolicy,
} from "@/lib/domain/master-election";
import type { components } from "@/lib/api/schema";

interface MergePlan {
  entity_id: string;
  master_key: string | null;
  member_count: number;
  member_records: string[];
  golden_given_name: string | null;
  golden_family_name: string | null;
  golden_email: string | null;
  golden_phone_e164: string | null;
  golden_company_name: string | null;
  golden_domain: string | null;
}

/** The server's own CSV header, in its order — the file must not depend on which
 * of the two producers a caller reached. */
const COMMON_COLUMNS = ["entity_id", "master_key", "member_count", "member_records"] as const;
const PERSON_COLUMNS = [
  ...COMMON_COLUMNS,
  "golden_given_name",
  "golden_family_name",
  "golden_email",
  "golden_phone_e164",
] as const;
const ACCOUNT_COLUMNS = [
  ...COMMON_COLUMNS,
  "golden_company_name",
  "golden_domain",
  "golden_phone_e164",
] as const;

function csvPlan(plan: components["schemas"]["MergePlan"]): MergePlan {
  return {
    entity_id: plan.entity_id,
    master_key: plan.master_key ?? plan.master_record_key ?? null,
    member_count: plan.member_count ?? plan.member_records.length,
    member_records: plan.member_records,
    golden_given_name: plan.given_name ?? null,
    golden_family_name: plan.family_name ?? null,
    golden_email: plan.email ?? null,
    golden_phone_e164: plan.phone_e164 ?? null,
    golden_company_name: plan.company_name ?? null,
    golden_domain: plan.domain ?? null,
  };
}

// csvCell/csvRow live in @/lib/bff/csv — shared with segments/export, and the
// one place formula injection is neutralized. `member_records` is the only list
// column, and `;` (the separator the server's own CSV writer uses) is the
// default there.

/**
 * The pre-merge report (Cloudingo parity): every entity the engine would merge,
 * which member it would keep as master, and the golden values that survive.
 *
 * The shared Rust query returns the elected records and the dataset type.
 * Keep the browser's CSV column order for each type while this adapter
 * serves older web releases.
 *
 * `policy` is validated against the mirrored vocabulary before the call so a
 * typo is a 422 from us with the list in it, not a round trip. The server
 * validates again — it is the authority, and this is only the early answer.
 */
export async function GET(
  request: Request,
  { params }: { params: Promise<{ org: string; ds: string }> },
): Promise<NextResponse> {
  return respond(async () => {
    const { org, ds } = await params;
    const access = await requireDatasetAccess(org, ds, "viewer");
    const url = new URL(request.url);

    const policy = url.searchParams.get("policy") ?? DEFAULT_MASTER_ELECTION_POLICY;
    if (!isMasterElectionPolicy(policy)) {
      throw new BffFailure(422, "validation", `unknown master-election policy ${policy}`);
    }
    const since = url.searchParams.get("since");
    const format = url.searchParams.get("format") ?? "csv";
    if (format !== "csv" && format !== "json") {
      throw new BffFailure(422, "validation", "format must be csv or json");
    }

    const searchParams = new URLSearchParams({ policy, format: "json" });
    if (since) searchParams.set("since", since);
    const { items, entity_type } = await forward(
      access,
      `/v1/orgs/${org}/datasets/${ds}/merge-plans`,
      {
        searchParams,
      },
    );

    if (format === "json") {
      return NextResponse.json({ items, policy, entity_type });
    }

    const columns = entity_type === "account" ? ACCOUNT_COLUMNS : PERSON_COLUMNS;
    const lines = [columns.join(",")];
    for (const item of items) {
      const plan = csvPlan(item);
      lines.push(csvRow(columns.map((field) => plan[field])));
    }
    return new NextResponse(lines.join("\n") + "\n", {
      headers: {
        "content-type": "text/csv; charset=utf-8",
        // The policy is in the filename because the choice is invisible in the
        // rows: two reports of one lake differ only in `master_key`.
        "content-disposition": `attachment; filename="${csvFilename(`pre-merge-${org}-${policy}`)}.csv"`,
      },
    });
  });
}
