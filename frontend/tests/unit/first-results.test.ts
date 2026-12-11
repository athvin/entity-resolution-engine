import { describe, expect, it } from "vitest";

import { firstResultsFigures, isFirstResults } from "@/lib/domain/first-results";
import type { RunRow } from "@/lib/query/hooks";

const METRICS = {
  records: 1200,
  entities: 940,
  duplicate_groups: 210,
  records_in_duplicate_groups: 470,
  open_reviews: 18,
};

const run = (status: string): RunRow => ({
  id: `run-${status}`,
  mode: "full",
  status,
  config_hash: "config-1",
  started_at: "2026-01-01T00:00:00Z",
});

describe("firstResultsFigures", () => {
  it("tells the run in the order it happened, each against the records that went in", () => {
    expect(firstResultsFigures(METRICS)).toEqual([
      { key: "records", label: "Records in", value: 1200, share: 1 },
      { key: "groups", label: "Duplicate groups", value: 210, share: 0.175 },
      { key: "folded", label: "Records folded", value: 260, share: 260 / 1200 },
      { key: "golden", label: "Golden records out", value: 940, share: 940 / 1200 },
      { key: "close", label: "Close calls waiting", value: 18, share: 0.015 },
    ]);
  });

  it("draws no bar for an empty corpus rather than dividing by zero", () => {
    const empty = { ...METRICS, records: 0, entities: 0, duplicate_groups: 0, open_reviews: 0 };
    expect(firstResultsFigures(empty).map((figure) => figure.share)).toEqual([0, 0, 0, 0, 0]);
  });

  it("never folds a negative number of records", () => {
    const odd = { ...METRICS, records: 10, entities: 12 };
    expect(firstResultsFigures(odd).find((figure) => figure.key === "folded")?.value).toBe(0);
  });
});

describe("isFirstResults", () => {
  it("is the first results while the ledger holds exactly one succeeded run", () => {
    expect(isFirstResults(1200, [run("succeeded")], false)).toBe(true);
    expect(isFirstResults(1200, [run("succeeded"), run("failed")], false)).toBe(true);
  });

  it("is not, once a second run has succeeded or before any records exist", () => {
    expect(isFirstResults(1200, [run("succeeded"), run("succeeded")], false)).toBe(false);
    expect(isFirstResults(0, [run("succeeded")], true)).toBe(false);
  });

  it("bridges a run seen to succeed until the ledger has caught up", () => {
    // The metrics can land before the ledger does: no succeeded run yet, but
    // one was just seen to finish, so the card shows rather than a gap.
    expect(isFirstResults(1200, [], true)).toBe(true);
    // Without having seen one, records and an empty ledger are not a first run.
    expect(isFirstResults(1200, [], false)).toBe(false);
  });
});
