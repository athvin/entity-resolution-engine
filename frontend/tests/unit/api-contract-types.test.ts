import { expectTypeOf, it } from "vitest";

import type {
  MatchSegments,
  OperationFor,
  SuccessBody,
  UpstreamResponse,
} from "@/lib/api/contract";
import type { components, paths } from "@/lib/api/schema";
import type { AdminOrgDetail, AdminOrgRow, ProvisionResult } from "@/lib/query/admin";
import type { MemberRow, PendingInvite } from "@/lib/query/members";
import type { DatasetSummary } from "@/lib/query/datasets";
import type { RunRow } from "@/lib/query/hooks";

it("maps concrete BFF paths to one generated operation response", () => {
  expectTypeOf<
    MatchSegments<"/v1/orgs/acme/datasets/default/runs", "/v1/orgs/{org}/datasets/{ds}/runs">
  >().toEqualTypeOf<true>();
  expectTypeOf<OperationFor<"/v1/orgs/acme/datasets/default/runs", "get">>().toEqualTypeOf<
    paths["/v1/orgs/{org}/datasets/{ds}/runs"]["get"]
  >();
  expectTypeOf<UpstreamResponse<"/v1/orgs/${string}/datasets/${string}/config">>().toEqualTypeOf<
    components["schemas"]["ConfigVersionView"]
  >();
  expectTypeOf<UpstreamResponse<"/v1/orgs/acme/datasets/default/runs">>().toEqualTypeOf<
    components["schemas"]["RunItem"][]
  >();
  expectTypeOf<UpstreamResponse<"/v1/orgs/acme/datasets/default/runs?limit=20">>().toEqualTypeOf<
    components["schemas"]["RunItem"][]
  >();
});

it("keeps BFF overrides specific to their method and strips query strings", () => {
  expectTypeOf<UpstreamResponse<"/api/admin/orgs">>().toEqualTypeOf<AdminOrgRow[]>();
  expectTypeOf<UpstreamResponse<"/api/admin/orgs", "post">>().toEqualTypeOf<ProvisionResult>();
  expectTypeOf<UpstreamResponse<"/api/admin/orgs/acme">>().toEqualTypeOf<AdminOrgDetail>();
  expectTypeOf<UpstreamResponse<"/api/orgs/acme/members">>().toEqualTypeOf<{
    members: MemberRow[];
    invites: PendingInvite[];
  }>();
});

it("matches parameters in the final path segment", () => {
  expectTypeOf<MatchSegments<"/v1/orgs/acme", "/v1/orgs/{org}">>().toEqualTypeOf<true>();
  expectTypeOf<
    MatchSegments<"/v1/orgs/acme", "/v1/orgs/{org}/ai-settings">
  >().toEqualTypeOf<false>();
  expectTypeOf<
    MatchSegments<"/v1/orgs/acme", "/v1/orgs/{org}/datasets/{ds}">
  >().toEqualTypeOf<false>();
  expectTypeOf<OperationFor<"/v1/orgs/acme", "get">>().toEqualTypeOf<
    paths["/v1/orgs/{org}"]["get"]
  >();
  expectTypeOf<SuccessBody<paths["/v1/orgs/{org}"]["get"]>>().toEqualTypeOf<
    components["schemas"]["OrgView"]
  >();
  expectTypeOf<UpstreamResponse<"/v1/orgs/acme">>().toEqualTypeOf<
    components["schemas"]["OrgView"]
  >();
  expectTypeOf<UpstreamResponse<"/v1/orgs/acme/datasets/default/config">>().toEqualTypeOf<
    components["schemas"]["ConfigVersionView"]
  >();
});

it("does not apply a dataset detail override to nested dataset routes", () => {
  expectTypeOf<
    UpstreamResponse<"/api/orgs/acme/datasets/default">
  >().toEqualTypeOf<DatasetSummary>();
  expectTypeOf<UpstreamResponse<"/api/orgs/acme/datasets/default/runs">>().toEqualTypeOf<
    RunRow[]
  >();
});

it("does not confuse static suffixes after path parameters", () => {
  expectTypeOf<UpstreamResponse<"/v1/orgs/acme/audit">>().toExtend<{ action: string }[]>();
  expectTypeOf<UpstreamResponse<"/v1/orgs/acme/audit">>().not.toEqualTypeOf<
    components["schemas"]["OrgResources"]
  >();
});
