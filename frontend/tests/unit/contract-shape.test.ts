import { describe, expect, it } from "vitest";

import { contractTemplate, writeProblems } from "../support/contract-shape";

// The gate on the mock's write responses (#1354), proved against the cases
// that motivated it: each was a mock answer the server never gives.
const RESOLVE = "/v1/orgs/acme-dev/datasets/default/reviews/01jmrev0001:resolve";

/** A response body as the wire carries it: JSON text, as the server sends it. */
const wire = (json: string): unknown => JSON.parse(json);

describe("contractTemplate", () => {
  it("maps the mock's custom-method spelling onto the contract's path", () => {
    expect(contractTemplate(RESOLVE)).toBe(
      "/v1/orgs/{org}/datasets/{ds}/reviews/{review_id}/resolve",
    );
    expect(contractTemplate("/v1/orgs/acme-dev/datasets/default/reviews:bulk-resolve")).toBe(
      "/v1/orgs/{org}/datasets/{ds}/reviews/bulk-resolve",
    );
  });

  it("knows a path the contract does not have", () => {
    expect(contractTemplate("/v1/orgs/acme-dev/nonsense/here")).toBeNull();
  });
});

describe("writeProblems", () => {
  it("passes a review decision answered the way the server answers it", () => {
    const body = wire(
      '{"status":"staged","action_id":"01jmaction1","pending_until_next_reconcile":false}',
    );
    expect(writeProblems({ method: "POST", path: RESOLVE, status: 200, body })).toEqual([]);
  });

  it("fails the mock's old answer: applied, with an assertion id and no action", () => {
    const body = { status: "applied", assertion_id: "01jmassert1" };
    const problems = writeProblems({ method: "POST", path: RESOLVE, status: 200, body });
    expect(problems).toContain(
      "POST /v1/orgs/{org}/datasets/{ds}/reviews/{review_id}/resolve → 200: $.action_id: required by the contract, missing",
    );
    expect(
      problems.some((problem) => problem.includes("$.assertion_id: not in the contract")),
    ).toBe(true);
  });

  it("fails an apply_now assertion answered with no apply job", () => {
    // The contract allows Staged or StagedApplied; this is neither, so the
    // nearest miss names what is wrong.
    const problems = writeProblems({
      method: "POST",
      path: "/v1/orgs/acme-dev/datasets/default/assertions",
      status: 200,
      body: { status: "applied", assertion_id: "01jmassert1" },
    });
    expect(problems[0]).toContain("matches none of the contract's 2 shapes");
  });

  it("checks a field's type, through a $ref", () => {
    const body = wire('{"status":"staged","action_id":42,"pending_until_next_reconcile":false}');
    expect(writeProblems({ method: "POST", path: RESOLVE, status: 200, body })).toEqual([
      "POST /v1/orgs/{org}/datasets/{ds}/reviews/{review_id}/resolve → 200: $.action_id: is integer, the contract says string",
    ]);
  });

  it("checks an error against the contract's default error body", () => {
    expect(
      writeProblems({
        method: "POST",
        path: RESOLVE,
        status: 409,
        body: { detail: "already resolved" },
      }),
    ).toEqual([]);
  });

  it("names a write the contract has no path for", () => {
    expect(
      writeProblems({
        method: "POST",
        path: "/v1/orgs/acme-dev/nonsense/here",
        status: 200,
        body: {},
      }),
    ).toEqual(["POST /v1/orgs/acme-dev/nonsense/here → 200: the contract has no such path"]);
  });

  it("reads an allOf as one object: each part's fields are declared for the whole", () => {
    // ModelCompiled is a ModelSummary plus `notes`. Checked part by part, each
    // part would call the other's fields invented.
    const problems = writeProblems({
      method: "POST",
      path: "/v1/orgs/acme-dev/datasets/default/models/compile",
      status: 201,
      body: { notes: [], invented: true },
    });
    expect(problems.some((problem) => problem.includes("$.notes"))).toBe(false);
    expect(problems.some((problem) => problem.includes("$.invented: not in the contract"))).toBe(
      true,
    );
  });
});
