import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { LoginForm } from "@/components/auth/login-form";
import { RequestResetForm } from "@/components/auth/request-reset-form";

/**
 * The Google button exists only where the server says Google sign-in is
 * offered (#1399): with the flag off it is not in the page at all, which is
 * what keeps production unchanged until the release ticket (#1408).
 */

let search = "";
vi.mock("next/navigation", () => ({
  useSearchParams: () => new URLSearchParams(search),
}));

afterEach(() => {
  cleanup();
  search = "";
});

describe("the login card", () => {
  it("has no Google button when Google sign-in is off", () => {
    render(<LoginForm google={false} />);
    expect(screen.queryByTestId("login-google")).toBeNull();
    expect(screen.queryByText("Continue with Google")).toBeNull();
  });

  it("links the Google button to the start route", () => {
    render(<LoginForm google />);
    expect(screen.getByRole("link", { name: "Continue with Google" })).toHaveAttribute(
      "href",
      "/api/auth/sso/google/start",
    );
  });

  it("carries next through to the start route, which sanitizes it", () => {
    search = "next=%2Facme%2Fdefault%2Frecords";
    render(<LoginForm google />);
    expect(screen.getByRole("link", { name: "Continue with Google" })).toHaveAttribute(
      "href",
      "/api/auth/sso/google/start?next=%2Facme%2Fdefault%2Frecords",
    );
  });

  it.each([
    ["sso_state", "that Google sign-in expired or was interrupted — start again"],
    [
      "sso_unverified",
      "your Google account's email isn't verified — verify it with Google, then try again",
    ],
    ["sso_disabled", "this account is disabled — ask your admin to restore it"],
    [
      "sso_unavailable",
      "Google sign-in isn't available right now — try again, or use your password",
    ],
    [
      "sso_no_access",
      "there's no workspace for this Google account yet — ask your admin for an invite",
    ],
  ])("says what to do next for ?error=%s", (code, copy) => {
    search = `error=${code}`;
    render(<LoginForm google />);
    expect(screen.getByTestId("login-error")).toHaveTextContent(copy);
  });

  it("shows nothing for an error code it does not know", () => {
    search = "error=constructor";
    render(<LoginForm google />);
    expect(screen.queryByTestId("login-error")).toBeNull();
  });
});

describe("the reset request card", () => {
  it("mentions Google only where Google sign-in is offered", () => {
    render(<RequestResetForm google={false} />);
    expect(screen.queryByTestId("reset-google-hint")).toBeNull();
    cleanup();
    render(<RequestResetForm google />);
    expect(screen.getByTestId("reset-google-hint")).toHaveTextContent(
      "Signed up with Google? Use Continue with Google instead.",
    );
  });
});
