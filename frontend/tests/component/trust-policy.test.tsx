import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { BffRequestError } from "@/lib/api/client";

/**
 * The trust policy an S3 connection's role needs (#1662): built from the
 * deployment's principal and this connection's external ID, and absent —
 * said as absent — when the deployment names no principal.
 */

const principal = vi.hoisted(() => {
  const state: { current: Record<string, unknown> } = {
    current: { data: undefined, isPending: true, isError: false, error: null },
  };
  return state;
});
vi.mock("@/lib/query/connections", () => ({
  useAwsPrincipal: () => principal.current,
}));

const { TrustPolicy } = await import("@/components/connections/trust-policy");

const AWS = {
  principal: "arn:aws:iam::123456789012:root",
  principal_arn_like: "arn:aws:iam::123456789012:role/er-dev-*",
};

beforeEach(() => {
  principal.current = { data: undefined, isPending: true, isError: false, error: null };
});

describe("TrustPolicy", () => {
  it("shows the policy that trusts this deployment's roles, with this connection's external ID", async () => {
    principal.current = { data: AWS, isPending: false, isError: false, error: null };
    const writeText = vi.fn(() => Promise.resolve());
    Object.assign(navigator, { clipboard: { writeText } });

    render(<TrustPolicy org="acme-dev" externalId="er-abc123" />);

    const policy: unknown = JSON.parse(screen.getByTestId("trust-policy-document").textContent);
    expect(policy).toEqual({
      Version: "2012-10-17",
      Statement: [
        {
          Effect: "Allow",
          Principal: { AWS: AWS.principal },
          Action: "sts:AssumeRole",
          Condition: {
            StringEquals: { "sts:ExternalId": "er-abc123" },
            ArnLike: { "aws:PrincipalArn": AWS.principal_arn_like },
          },
        },
      ],
    });
    expect(screen.getByTestId("trust-policy")).toHaveTextContent(AWS.principal_arn_like);

    fireEvent.click(screen.getByTestId("trust-policy-copy"));
    expect(writeText).toHaveBeenCalledWith(screen.getByTestId("trust-policy-document").textContent);
    await waitFor(() => {
      expect(screen.getByTestId("trust-policy-copy")).toHaveTextContent("Copied");
    });
  });

  it("says the deployment cannot assume a role when it names no principal, and shows no policy", () => {
    principal.current = {
      data: undefined,
      isPending: false,
      isError: true,
      error: new BffRequestError({ code: "internal", message: "not configured" }, 503),
    };
    render(<TrustPolicy org="acme-dev" externalId="er-abc123" />);

    expect(screen.getByTestId("trust-policy-unavailable")).toHaveTextContent(
      "not set up to assume a role in your account",
    );
    expect(screen.queryByTestId("trust-policy-document")).toBeNull();
  });

  it("tells a failed read apart from an unconfigured deployment", () => {
    principal.current = {
      data: undefined,
      isPending: false,
      isError: true,
      error: new BffRequestError({ code: "internal", message: "boom" }, 502),
    };
    render(<TrustPolicy org="acme-dev" externalId="er-abc123" />);

    expect(screen.getByTestId("trust-policy-unavailable")).toHaveTextContent("could not be loaded");
  });
});
