import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { JoinCard, type JoinInvite } from "@/components/auth/join-card";
import { WelcomeFlow } from "@/components/auth/front-door/welcome-flow";
import {
  PRODUCT_UPDATES_LABEL,
  ProductUpdatesCheckbox,
} from "@/components/auth/product-updates-checkbox";
import { EmailPreferencesView } from "@/components/settings/email-preferences";

/**
 * The product-update opt-in (#1847) as the person meets it: one labelled
 * checkbox, unticked at /welcome and /join, independent of the terms and never
 * required to go on — and the same choice in Settings → Profile, where it is
 * withdrawn exactly the way it was given.
 */

const bffFetch = vi.hoisted(() => vi.fn());
vi.mock("@/lib/api/client", () => ({
  bffFetch,
  BffRequestError: class BffRequestError extends Error {},
}));

beforeEach(() => {
  bffFetch.mockReset();
  vi.stubGlobal("matchMedia", (query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }));
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
});

/** The JSON body of the n-th call to `url`. */
function sentBody(url: string): Record<string, unknown> {
  const call = bffFetch.mock.calls.find(([called]) => called === url);
  expect(call, `${url} was called`).toBeDefined();
  return JSON.parse((call?.[1] as { body: string }).body) as Record<string, unknown>;
}

describe("the checkbox", () => {
  it("has a visible label that names the choice, and a 44px row as its target", () => {
    render(<ProductUpdatesCheckbox checked={false} onChange={vi.fn()} testId="updates" />);
    const box = screen.getByRole("checkbox", { name: PRODUCT_UPDATES_LABEL });
    expect(box).not.toBeChecked();
    expect(screen.getByText(PRODUCT_UPDATES_LABEL)).toBeVisible();
    expect(box.closest("label")).toHaveClass("min-h-11");
  });

  it("is a native control the keyboard can reach", () => {
    render(<ProductUpdatesCheckbox checked={false} onChange={vi.fn()} testId="updates" />);
    const box = screen.getByTestId("updates");
    expect(box.tagName).toBe("INPUT");
    expect(box).not.toHaveAttribute("tabindex", "-1");
    box.focus();
    expect(box).toHaveFocus();
  });
});

describe("/welcome's founder step", () => {
  async function toFounderStep() {
    render(<WelcomeFlow email="dana@new.test" name="Dana" />);
    fireEvent.click(await screen.findByTestId("welcome-continue"));
    fireEvent.change(screen.getByTestId("welcome-name"), { target: { value: "Acme Ops" } });
    fireEvent.click(screen.getByTestId("welcome-name-next"));
    expect(screen.getByTestId("welcome-card")).toHaveAttribute("data-beat", "kind");
  }

  it("starts unticked, and ticking it never stands in for the terms", async () => {
    await toFounderStep();
    const updates = screen.getByTestId("welcome-updates");
    expect(updates).not.toBeChecked();
    fireEvent.click(updates);
    expect(updates).toBeChecked();
    expect(screen.getByTestId("welcome-terms")).not.toBeChecked();
    expect(screen.getByTestId("welcome-submit")).toBeDisabled();
  });

  it("is not required to create the workspace, and is sent as false when unticked", async () => {
    bffFetch.mockResolvedValue({ org: "acme-ops", state: "provisioning" });
    await toFounderStep();
    fireEvent.click(screen.getByTestId("welcome-terms"));
    expect(screen.getByTestId("welcome-submit")).toBeEnabled();
    await act(async () => {
      fireEvent.click(screen.getByTestId("welcome-submit"));
      await Promise.resolve();
    });
    expect(sentBody("/api/auth/signup/workspace")).toMatchObject({
      terms_accepted: true,
      marketing_opt_in: false,
    });
  });

  it("is sent as true only when ticked", async () => {
    bffFetch.mockResolvedValue({ org: "acme-ops", state: "provisioning" });
    await toFounderStep();
    fireEvent.click(screen.getByTestId("welcome-terms"));
    fireEvent.click(screen.getByTestId("welcome-updates"));
    await act(async () => {
      fireEvent.click(screen.getByTestId("welcome-submit"));
      await Promise.resolve();
    });
    expect(sentBody("/api/auth/signup/workspace")).toMatchObject({ marketing_opt_in: true });
  });
});

describe("/join", () => {
  const invite: JoinInvite = {
    invite_id: "inv-1",
    org: "globex",
    org_name: "Globex",
    role: "steward",
    invited_by: "ada@globex.test",
    expires_at: "2026-12-20T00:00:00Z",
  };

  it("starts unticked, and Join does not wait for it", async () => {
    bffFetch.mockResolvedValue({ ok: true, redirect: "/globex" });
    render(<JoinCard email="jo@globex.test" live={[invite]} expired={[]} canFound={false} />);
    expect(screen.getByTestId("join-updates")).not.toBeChecked();
    const join = await screen.findByTestId("join-submit");
    expect(join).toBeEnabled();
    await act(async () => {
      fireEvent.click(join);
      await Promise.resolve();
    });
    expect(sentBody("/api/auth/join")).toEqual({ invite_ids: ["inv-1"], marketing_opt_in: false });
  });

  it("sends the opt-in when ticked", async () => {
    bffFetch.mockResolvedValue({ ok: true, redirect: "/globex" });
    render(<JoinCard email="jo@globex.test" live={[invite]} expired={[]} canFound={false} />);
    fireEvent.click(screen.getByTestId("join-updates"));
    await act(async () => {
      fireEvent.click(await screen.findByTestId("join-submit"));
      await Promise.resolve();
    });
    expect(sentBody("/api/auth/join")).toEqual({ invite_ids: ["inv-1"], marketing_opt_in: true });
  });

  it("is not offered when there is nothing to join", () => {
    render(<JoinCard email="jo@globex.test" live={[]} expired={[invite]} canFound={false} />);
    expect(screen.queryByTestId("join-updates")).toBeNull();
  });
});

describe("Settings → Profile", () => {
  function view(productUpdates: boolean | null, onChange = vi.fn()) {
    return render(
      <EmailPreferencesView
        productUpdates={productUpdates}
        busy={false}
        saved={null}
        failure={null}
        onChange={onChange}
      />,
    );
  }

  it("shows the current choice in the same words, and waits for it to load", () => {
    const loading = view(null);
    expect(
      screen.getByRole("checkbox", { name: /Email me product updates and tips/ }),
    ).toBeDisabled();
    loading.unmount();
    view(true);
    expect(screen.getByTestId("email-product-updates")).toBeChecked();
  });

  it("opts in and withdraws through the same control", () => {
    const onChange = vi.fn();
    const off = view(false, onChange);
    fireEvent.click(screen.getByTestId("email-product-updates"));
    expect(onChange).toHaveBeenLastCalledWith(true);
    off.unmount();
    view(true, onChange);
    fireEvent.click(screen.getByTestId("email-product-updates"));
    expect(onChange).toHaveBeenLastCalledWith(false);
  });

  it("says what a change did, and why one failed", () => {
    render(
      <EmailPreferencesView
        productUpdates={false}
        busy={false}
        saved="Saved — no more product update emails."
        failure="email choices are not changed while viewing as a tenant"
        onChange={vi.fn()}
      />,
    );
    expect(screen.getByRole("status")).toHaveTextContent("no more product update emails");
    expect(screen.getByRole("alert")).toHaveTextContent("viewing as a tenant");
  });
});
