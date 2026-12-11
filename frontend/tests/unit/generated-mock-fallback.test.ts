import { describe, expect, it } from "vitest";

import {
  generatedResponse,
  generatedRoutes,
  sampleForSchema,
} from "../mock-erserver/generated-fallback.mjs";

describe("OpenAPI-generated mock fallback", () => {
  it("covers a non-vacuous operation set", () => {
    expect(generatedRoutes.length).toBeGreaterThan(100);
    expect(new Set(generatedRoutes.map((route) => `${route.method} ${route.template}`)).size).toBe(
      generatedRoutes.length,
    );
  });

  it("matches concrete path parameters and returns a generated RunItem", () => {
    const response = generatedResponse("GET", "/v1/orgs/acme/datasets/default/runs");
    expect(response?.status).toBe(200);
    expect(response?.generated).toBe(true);
    const rows = response?.body as { id: string; state: string }[];
    expect(rows).toHaveLength(1);
    expect(rows[0]?.id).toBe("er-mock");
  });

  it("answers the merge and split preview and confirmation operations", () => {
    for (const action of ["merge", "split"]) {
      for (const phase of ["preview", "confirm"]) {
        const response = generatedResponse(
          "POST",
          `/internal/web/orgs/acme/datasets/default/entities/e1/${action}/${phase}`,
        );
        expect(response?.status).toBe(200);
        expect(response?.generated).toBe(true);
      }
    }
  });

  it("does not invent an undocumented route", () => {
    expect(generatedResponse("GET", "/v1/not-a-real-route")).toBeUndefined();
  });

  it("resolves local references and required object fields", () => {
    expect(
      sampleForSchema({
        type: "object",
        required: ["id"],
        properties: {
          id: { type: "string" },
          optional: { type: "string" },
        },
      }),
    ).toEqual({ id: "er-mock" });
    expect(sampleForSchema({ enum: ["person", "account"] })).toBe("person");
  });
});
