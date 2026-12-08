import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { LoginDoorCard } from "@/components/auth/front-door/login-door";
import { LoginForm } from "@/components/auth/login-form";
import { RequestResetForm } from "@/components/auth/request-reset-form";

/**
 * The Google button exists only where the server says Google sign-in is
 * offered (#1399): with the flag off `/login` renders today's card, which has
 * no Google button at all — that is what keeps production unchanged until the
 * release ticket (#1408). With it on, the page renders the front door's card
 * (#1403), whose first action is Google and whose password form is one press
 * away.
 */

/** What the login page hands the card with Google the only provider on. */
const GOOGLE = [{ id: "google", label: "Google" }];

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
    render(<LoginForm />);
    expect(screen.queryByTestId("login-google")).toBeNull();
    expect(screen.queryByText("Continue with Google")).toBeNull();
  });

  it("links the Google button to the start route", () => {
    render(<LoginDoorCard signupEnabled={false} providers={GOOGLE} />);
    expect(screen.getByRole("link", { name: "Continue with Google" })).toHaveAttribute(
      "href",
      "/api/auth/sso/google/start",
    );
  });

  it("carries next through to the start route, which sanitizes it", () => {
    search = "next=%2Facme%2Fdefault%2Frecords";
    render(<LoginDoorCard signupEnabled={false} providers={GOOGLE} />);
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
    render(<LoginDoorCard signupEnabled={false} providers={GOOGLE} />);
    expect(screen.getByTestId("login-error")).toHaveTextContent(copy);
  });

  it("shows nothing for an error code it does not know", () => {
    search = "error=constructor";
    render(<LoginDoorCard signupEnabled={false} providers={GOOGLE} />);
    expect(screen.queryByTestId("login-error")).toBeNull();
  });

  it("keeps the same password form one press away, behind a native disclosure", () => {
    render(<LoginDoorCard signupEnabled={false} providers={GOOGLE} />);
    const disclosure = screen.getByTestId("login-password");
    expect(disclosure.tagName).toBe("DETAILS");
    expect(disclosure).not.toHaveAttribute("open");
    expect(screen.getByTestId("login-password-toggle")).toHaveTextContent("Use email and password");
    expect(screen.getByTestId("login-submit")).toBeInTheDocument();
  });

  it("asks to create a workspace for intent=signup, only while signup is on", () => {
    search = "intent=signup";
    render(<LoginDoorCard signupEnabled providers={GOOGLE} />);
    expect(screen.getByTestId("login-headline")).toHaveTextContent("Create your workspace");
    cleanup();
    render(<LoginDoorCard signupEnabled={false} providers={GOOGLE} />);
    expect(screen.getByTestId("login-headline")).toHaveTextContent("Sign in to your workspace");
  });

  it("is the plain sign-in card for anyone arriving without intent=signup", () => {
    render(<LoginDoorCard signupEnabled providers={GOOGLE} />);
    expect(screen.getByTestId("login-headline")).toHaveTextContent("Sign in to your workspace");
  });

  it("shows today's ?error= line on the card when Google sign-in is off", () => {
    search = "error=no-workspace";
    render(<LoginForm />);
    expect(screen.getByTestId("login-error")).toHaveTextContent(
      "this account has no workspace yet — ask an admin for an invite",
    );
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

/**
 * `?intent=signup` is where /pricing's Start free lands (#1632). While
 * self-serve signup is off it must say so rather than show a bare sign-in
 * form (#1823) — on today's card, and on the front door during #1408's
 * window with Google sign-in on but signup still off.
 */
describe("a signup visit while self-serve signup is off", () => {
  it("tells the visitor on today's card, and links to ask for an account", () => {
    search = "intent=signup";
    render(<LoginForm />);
    expect(screen.getByTestId("login-signup-soon")).toHaveTextContent(
      "Self-serve sign-up opens soon.",
    );
    expect(screen.getByRole("link", { name: "Ask us for an account" })).toHaveAttribute(
      "href",
      "/contact#general",
    );
    expect(screen.getByTestId("login-submit")).toBeInTheDocument();
  });

  it("tells the visitor on the front door while signup is still off", () => {
    search = "intent=signup";
    render(<LoginDoorCard signupEnabled={false} providers={GOOGLE} />);
    expect(screen.getByTestId("login-signup-soon")).toBeInTheDocument();
    expect(screen.getByTestId("login-headline")).toHaveTextContent("Sign in to your workspace");
  });

  it("is absent once signup is on: the card becomes the signup card", () => {
    search = "intent=signup";
    render(<LoginDoorCard signupEnabled={true} providers={GOOGLE} />);
    expect(screen.queryByTestId("login-signup-soon")).toBeNull();
    expect(screen.getByTestId("login-headline")).toHaveTextContent("Create your workspace");
  });

  it("is absent on a plain sign-in visit", () => {
    render(<LoginForm />);
    expect(screen.queryByTestId("login-signup-soon")).toBeNull();
    render(<LoginDoorCard signupEnabled={false} providers={GOOGLE} />);
    expect(screen.queryByTestId("login-signup-soon")).toBeNull();
  });
});
