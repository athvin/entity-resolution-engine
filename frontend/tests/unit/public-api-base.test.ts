import { describe, expect, it } from "vitest";

import contract from "@/lib/api/openapi.public.json";
import { CONTRACT_API_BASE, datasetSlug, firstCall, publicApiBase } from "@/lib/domain/public-api";

describe("publicApiBase", () => {
  it("is the contract's own server", () => {
    expect(contract.servers[0]?.url).toBe(CONTRACT_API_BASE);
  });

  it("points the app on the contract's apex at the contract's hostname", () => {
    expect(publicApiBase("https://dupezero.com")).toBe("https://api.dupezero.com");
  });

  it("is any other origin's own, since every origin serves /v1", () => {
    expect(publicApiBase("https://ci.dev.dupezero.com")).toBe("https://ci.dev.dupezero.com");
    expect(publicApiBase("http://localhost:3100")).toBe("http://localhost:3100");
    expect(publicApiBase("https://ci.dev.dupezero.com/")).toBe("https://ci.dev.dupezero.com");
  });

  it("falls back to the contract when the origin is unknown or unreadable", () => {
    expect(publicApiBase(undefined)).toBe(CONTRACT_API_BASE);
    expect(publicApiBase("")).toBe(CONTRACT_API_BASE);
    expect(publicApiBase("not a url")).toBe(CONTRACT_API_BASE);
  });
});

describe("firstCall", () => {
  it("reads the dataset back, with the key only ever as $ER_API_KEY", () => {
    const call = firstCall("https://api.dupezero.com", "acme", "meridian-sample");
    expect(call).toBe(
      'curl --fail-with-body "https://api.dupezero.com/v1/orgs/acme/datasets/meridian-sample" \\\n  -H "Authorization: Bearer $ER_API_KEY"',
    );
    expect(call).not.toMatch(/erk_/);
  });

  it("reads the organization back when there is no dataset", () => {
    expect(firstCall("http://localhost:3100", "acme", null)).toContain(
      '"http://localhost:3100/v1/orgs/acme"',
    );
  });
});

describe("datasetSlug", () => {
  it("accepts a dataset name and nothing that could leave the path", () => {
    expect(datasetSlug("meridian-sample")).toBe("meridian-sample");
    expect(datasetSlug("people_2")).toBe("people_2");
    expect(datasetSlug("../admin")).toBeNull();
    expect(datasetSlug("A B")).toBeNull();
    expect(datasetSlug(["x"])).toBeNull();
    expect(datasetSlug(undefined)).toBeNull();
  });
});
