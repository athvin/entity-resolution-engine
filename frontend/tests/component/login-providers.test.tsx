import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { AcceptInvite } from "@/components/auth/accept-invite";
import { LoginDoorCard } from "@/components/auth/front-door/login-door";
import { ssoStartHref } from "@/lib/domain/sso";

/**
 * One "Continue with <provider>" per enabled registry provider (#1843), drawn
 * from nothing but the `{ id, label }` list the server hands the card. With
 * Google alone the card is the Google card it always was — the cases in
 * login-google.test.tsx — and these pin what changes once there are two.
 */

const GOOGLE = { id: "google", label: "Google" };
const ACME = { id: "acme", label: "Acme ID" };

let search = "";
vi.mock("next/navigation", () => ({
  useSearchParams: () => new URLSearchParams(search),
  useRouter: () => ({ push: vi.fn(), refresh: vi.fn() }),
}));

vi.mock("@/lib/api/client", () => ({
  BffRequestError: class extends Error {},
  bffFetch: () =>
    Promise.resolve({ org: "acme", email: "new@acme.test", role: "viewer", needs_account: true }),
}));

afterEach(() => {
  cleanup();
  search = "";
});

describe("the front door with one provider", () => {
  it("names Google in its copy and fills its one button, as before the registry", () => {
    render(<LoginDoorCard signupEnabled={false} providers={[GOOGLE]} />);
    expect(
      screen.getByText("Continue with the Google account your workspace knows you by."),
    ).toBeInTheDocument();
    const button = screen.getByRole("link", { name: "Continue with Google" });
    expect(button).toHaveAttribute("data-testid", "login-google");
    expect(button.className).toContain("bg-primary");
  });

  it("names the one provider it has, whichever it is", () => {
    search = "intent=signup&error=sso_unavailable";
    render(<LoginDoorCard signupEnabled providers={[ACME]} />);
    expect(screen.getByText(/Continue with Acme ID to set it up\.$/)).toBeInTheDocument();
    expect(screen.getByTestId("login-error")).toHaveTextContent(
      "Acme ID sign-in isn't available right now — try again, or use your password",
    );
  });
});

describe("the front door with two providers", () => {
  it("draws a button for each, in the order given, each to its own start route", () => {
    search = "next=%2Facme%2Fdefault%2Frecords";
    render(<LoginDoorCard signupEnabled={false} providers={[GOOGLE, ACME]} />);
    const links = screen.getAllByRole("link", { name: /^Continue with / });
    expect(links.map((link) => link.textContent)).toEqual([
      "Continue with Google",
      "Continue with Acme ID",
    ]);
    expect(screen.getByTestId("login-google")).toHaveAttribute(
      "href",
      "/api/auth/sso/google/start?next=%2Facme%2Fdefault%2Frecords",
    );
    expect(screen.getByTestId("login-acme")).toHaveAttribute(
      "href",
      "/api/auth/sso/acme/start?next=%2Facme%2Fdefault%2Frecords",
    );
  });

  it("weights them equally — neither is the filled default", () => {
    render(<LoginDoorCard signupEnabled={false} providers={[GOOGLE, ACME]} />);
    for (const id of ["login-google", "login-acme"]) {
      expect(screen.getByTestId(id).className).toContain("border-input");
      expect(screen.getByTestId(id).className).not.toContain("bg-primary");
    }
  });

  it("names no provider in copy that cannot know which one was used", () => {
    search = "error=sso_state";
    render(<LoginDoorCard signupEnabled={false} providers={[GOOGLE, ACME]} />);
    expect(
      screen.getByText("Continue with the account your workspace knows you by."),
    ).toBeInTheDocument();
    expect(screen.getByTestId("login-error")).toHaveTextContent(
      "that sign-in expired or was interrupted — start again",
    );
    expect(screen.getByTestId("login-error").textContent).not.toMatch(/Google|Acme/);
  });
});

describe("the invite page", () => {
  it("offers each provider with the invite riding along", async () => {
    render(<AcceptInvite token="tok_abcdefghijklmnopqrstuvwxyz" providers={[GOOGLE, ACME]} />);
    expect(await screen.findByTestId("invite-google")).toHaveAttribute(
      "href",
      "/api/auth/sso/google/start?invite=tok_abcdefghijklmnopqrstuvwxyz",
    );
    expect(screen.getByTestId("invite-acme")).toHaveAttribute(
      "href",
      "/api/auth/sso/acme/start?invite=tok_abcdefghijklmnopqrstuvwxyz",
    );
    expect(screen.getByTestId("invite-acme")).toHaveTextContent("Continue with Acme ID");
  });

  it("offers none when no provider is on", async () => {
    render(<AcceptInvite token="tok_abcdefghijklmnopqrstuvwxyz" providers={[]} />);
    expect(await screen.findByTestId("invite-accept")).toBeInTheDocument();
    expect(screen.queryByText(/^Continue with /)).toBeNull();
  });
});

describe("ssoStartHref", () => {
  it("builds the same links the Google-only pages did", () => {
    expect(ssoStartHref("google")).toBe("/api/auth/sso/google/start");
    expect(ssoStartHref("google", { next: null })).toBe("/api/auth/sso/google/start");
    expect(ssoStartHref("google", { next: "/a b/(c)" })).toBe(
      `/api/auth/sso/google/start?next=${encodeURIComponent("/a b/(c)")}`,
    );
    expect(ssoStartHref("google", { intent: "link", next: "/acme/settings/profile" })).toBe(
      "/api/auth/sso/google/start?intent=link&next=%2Facme%2Fsettings%2Fprofile",
    );
  });
});
