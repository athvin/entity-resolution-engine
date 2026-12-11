import { describe, expect, it } from "vitest";

import { parseDataset } from "@/lib/entities/bindings/Dataset";
import { parseOrg } from "@/lib/entities/bindings/Org";

const dataset = {
  id: "dataset-1",
  org_id: "org-1",
  name: "default",
  display_name: null,
  entity_type: "person",
  config_path: "config.yaml",
  env: {},
  drop_root: null,
  s3_ingest_bucket: null,
  s3_ingest_prefix: null,
  active_config_version: null,
  state: "active",
  sample: null,
  created_at: "2024-01-01T00:00:00Z",
  updated_at: "2024-01-01T00:00:00Z",
};

const org = {
  id: "org-1",
  name: "acme",
  config_path: "config.yaml",
  env: {},
  drop_root: null,
  s3_ingest_bucket: null,
  s3_ingest_prefix: null,
  active_config_version: null,
  state: "active",
  max_concurrent_jobs: null,
  record_allowance: null,
  plan: "free",
  created_at: "2024-01-01T00:00:00Z",
  updated_at: "2024-01-01T00:00:00Z",
};

describe("generated binding validation", () => {
  it("accepts declared values and preserves nullable values", () => {
    expect(parseDataset(dataset).entity_type).toBe("person");
    expect(parseOrg(org).plan).toBe("free");
    expect(parseOrg({ ...org, plan: null }).plan).toBeNull();
  });

  it("rejects values outside the declaration and null in required columns", () => {
    expect(() => parseDataset({ ...dataset, entity_type: "company" })).toThrow(TypeError);
    expect(() => parseDataset({ ...dataset, entity_type: null })).toThrow(TypeError);
    expect(() => parseOrg({ ...org, plan: "paid" })).toThrow(TypeError);
  });
});
