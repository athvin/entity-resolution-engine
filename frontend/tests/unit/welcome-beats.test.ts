// @vitest-environment node
import { describe, expect, it } from "vitest";

import { PHASES as SERVER_PHASES } from "@/lib/auth/signup-status";
import {
  landedPhases,
  nameIsValid,
  PHASES,
  reduceWelcome,
  WELCOME_START,
  type WelcomeEvent,
  type WelcomeState,
} from "@/lib/domain/welcome-beats";

/**
 * /welcome's beats (#1403): a beat moves only on an event, and the
 * provisioning scene shows a phase only once the status endpoint reported it.
 */

function run(...events: WelcomeEvent[]): WelcomeState {
  return events.reduce(reduceWelcome, WELCOME_START);
}

const TO_KIND: WelcomeEvent[] = [
  { type: "continue" },
  { type: "name", name: "Acme Ops" },
  { type: "submit-name" },
];
const CREATED: WelcomeEvent = { type: "created", org: "acme-ops", failed: false };
const status = (phase: (typeof PHASES)[number], failed = false): WelcomeEvent => ({
  type: "status",
  org: "acme-ops",
  phase,
  failed,
});

describe("the phases", () => {
  it("are the server's phases, in the server's order", () => {
    expect(PHASES).toEqual(SERVER_PHASES);
  });
});

describe("a beat moves only on an event", () => {
  it("starts on the identity card", () => {
    expect(WELCOME_START.beat).toBe("identity");
  });

  it("walks identity → name → kind on Continue and a valid name", () => {
    expect(run({ type: "continue" }).beat).toBe("name");
    expect(run(...TO_KIND).beat).toBe("kind");
  });

  it("holds on the name beat until the name is 2–60 characters", () => {
    expect(
      run({ type: "continue" }, { type: "name", name: " a " }, { type: "submit-name" }).beat,
    ).toBe("name");
    expect(nameIsValid("x".repeat(61))).toBe(false);
    expect(nameIsValid("ab")).toBe(true);
  });

  it("goes back a beat, keeping what was typed", () => {
    const back = run(...TO_KIND, { type: "back" });
    expect(back).toMatchObject({ beat: "name", name: "Acme Ops" });
    expect(reduceWelcome(back, { type: "back" }).beat).toBe("identity");
  });

  it("ignores events meant for another beat", () => {
    expect(run({ type: "kind", kind: "account" }).kind).toBe("person");
    expect(run({ type: "terms", accepted: true }).terms).toBe(false);
    expect(run(CREATED).beat).toBe("identity");
  });

  it("keeps the kind and the terms chosen on the kind beat", () => {
    const state = run(
      ...TO_KIND,
      { type: "kind", kind: "account" },
      { type: "terms", accepted: true },
    );
    expect(state).toMatchObject({ beat: "kind", kind: "account", terms: true });
  });
});

describe("product updates (#1847)", () => {
  it("start off, and stay off when the terms are accepted", () => {
    expect(WELCOME_START.updates).toBe(false);
    expect(run(...TO_KIND, { type: "terms", accepted: true }).updates).toBe(false);
  });

  it("are chosen on the founder step only, independently of the terms", () => {
    expect(run({ type: "updates", accepted: true }).updates).toBe(false);
    const chosen = run(...TO_KIND, { type: "updates", accepted: true });
    expect(chosen).toMatchObject({ beat: "kind", updates: true, terms: false });
    expect(reduceWelcome(chosen, { type: "updates", accepted: false }).updates).toBe(false);
  });

  it("survive going back a beat", () => {
    const back = run(...TO_KIND, { type: "updates", accepted: true }, { type: "back" });
    expect(reduceWelcome(back, { type: "submit-name" })).toMatchObject({
      beat: "kind",
      updates: true,
    });
  });
});

describe("the provisioning scene shows only what the server reported", () => {
  it("shows no phase on creation: the first lands with the first report", () => {
    const created = run(...TO_KIND, CREATED);
    expect(created).toMatchObject({ beat: "provisioning", org: "acme-ops", phase: null });
    expect(landedPhases(created)).toEqual([]);
    expect(landedPhases(reduceWelcome(created, status("registered")))).toEqual(["registered"]);
  });

  it("jumps to a phase that arrives early, landing everything before it at once", () => {
    const state = run(...TO_KIND, CREATED, status("registered"), status("dataset_ready"));
    expect(landedPhases(state)).toEqual([
      "registered",
      "provisioning",
      "config_ready",
      "dataset_ready",
    ]);
  });

  it("never rewinds on a late or out-of-order poll", () => {
    const state = run(...TO_KIND, CREATED, status("keys_ready"), status("provisioning"));
    expect(state.phase).toBe("keys_ready");
  });

  it("ignores a report for another workspace", () => {
    const state = run(...TO_KIND, CREATED, {
      type: "status",
      org: "someone-else",
      phase: "active",
      failed: false,
    });
    expect(state).toMatchObject({ beat: "provisioning", phase: null });
  });

  it("reaches the ready beat only when the server says active", () => {
    const keys = run(...TO_KIND, CREATED, status("keys_ready"));
    expect(keys.beat).toBe("provisioning");
    expect(reduceWelcome(keys, status("active")).beat).toBe("ready");
  });

  it("says a failure, keeps what landed, and starts over from the top on Try again", () => {
    const failed = run(...TO_KIND, CREATED, status("config_ready"), status("provisioning", true));
    expect(failed).toMatchObject({ beat: "provisioning", phase: "config_ready", failed: true });
    const retried = reduceWelcome(failed, { type: "retry", org: "acme-ops", failed: false });
    expect(retried).toMatchObject({ phase: null, failed: false });
    expect(reduceWelcome(retried, status("active")).beat).toBe("ready");
  });

  it("ignores a report once ready", () => {
    const ready = run(...TO_KIND, CREATED, status("active"));
    expect(reduceWelcome(ready, status("registered", true))).toBe(ready);
  });
});
