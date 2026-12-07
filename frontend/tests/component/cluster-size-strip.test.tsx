import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { ClusterSizeBody } from "@/components/duplicates/cluster-size-strip";

describe("ClusterSizeBody (#1523)", () => {
  it("draws every size band and says how many records stand alone", () => {
    render(
      <ClusterSizeBody
        sizes={[
          { size: 1, entities: 394 },
          { size: 2, entities: 59 },
          { size: 3, entities: 30 },
          { size: 65, entities: 1 },
        ]}
      />,
    );
    expect(screen.getByTestId("cluster-size-2")).toHaveTextContent("2 records59 groups");
    expect(screen.getByTestId("cluster-size-4")).toHaveTextContent("0 groups");
    expect(screen.getByTestId("cluster-size-10+")).toHaveTextContent("1 group");
    expect(screen.getByTestId("cluster-sizes-summary")).toHaveTextContent(
      "90 groups hold more than one record, the largest 65. 394 records matched nothing and stand alone.",
    );
  });

  it("says when nothing has grouped yet", () => {
    render(<ClusterSizeBody sizes={[{ size: 1, entities: 1 }]} />);
    expect(screen.getByTestId("cluster-sizes-summary")).toHaveTextContent(
      "No group yet: all 1 records stand alone.",
    );
  });

  it("says when there are no entities at all", () => {
    render(<ClusterSizeBody sizes={[]} />);
    expect(screen.getByTestId("cluster-sizes-empty")).toHaveTextContent("No entities yet.");
  });
});
