import { describe, expect, it } from "vitest";

import { oneIn } from "@/components/runs/run-cost";

describe("oneIn", () => {
  it("says how many possible pairs there are per compared pair", () => {
    expect(oneIn(1_842, 124_750)).toBe("1 in 68");
    expect(oneIn(2_103_551, 3_406_104_515)).toBe("1 in 1,619");
  });

  it("says nothing when the ratio is not a reduction", () => {
    expect(oneIn(0, 100)).toBeNull();
    expect(oneIn(100, 100)).toBeNull();
    expect(oneIn(5, 0)).toBeNull();
  });
});
