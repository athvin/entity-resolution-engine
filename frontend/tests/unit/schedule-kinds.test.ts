import { describe, expect, it } from "vitest";

import { jobKindLabel } from "@/lib/domain/run-kinds";
import { SCHEDULE_KINDS, scheduleParams } from "@/lib/domain/schedule-kinds";

const PULL = { connection_id: "c1", object: "Account", source: "salesforce", mode: "incremental" };

describe("the kinds the Schedules screen offers", () => {
  it("offers six of the server's eight schedulable kinds, the everyday run first", () => {
    // `SCHEDULABLE_KINDS` in rust/crates/er-server/src/lib.rs also carries
    // `train` and `apply_approved`, which this screen deliberately does not
    // offer (#1610 scopes it to pulls and profiles). Anything here that is
    // NOT in the server's list would be a control the API refuses with a 422.
    expect(SCHEDULE_KINDS.map((entry) => entry.kind)).toEqual([
      "run_all_incremental",
      "run_all_full",
      "correct",
      "extract",
      "profile",
      "lake_maintain",
    ]);
  });

  it("names each kind the way the runs list names the job it starts", () => {
    for (const entry of SCHEDULE_KINDS) expect(entry.label).toBe(jobKindLabel(entry.kind));
  });
});

describe("scheduleParams", () => {
  it("sends a Salesforce pull the four fields the server's extract parser reads", () => {
    expect(scheduleParams("extract", PULL)).toEqual({ ok: true, params: PULL });
  });

  it("trims what was typed and keeps a full pull full", () => {
    expect(
      scheduleParams("extract", {
        connection_id: " c1 ",
        object: "  Contact ",
        source: "crm",
        mode: "full",
      }),
    ).toEqual({
      ok: true,
      params: { connection_id: "c1", object: "Contact", source: "crm", mode: "full" },
    });
  });

  it.each([
    ["connection_id", "choose a Salesforce connection"],
    ["object", "name the Salesforce object to pull"],
    ["source", "choose the source the records land in"],
  ] as const)("refuses a pull with no %s, saying what is missing", (field, message) => {
    expect(scheduleParams("extract", { ...PULL, [field]: "   " })).toEqual({
      ok: false,
      error: message,
    });
  });

  it("refuses a mode the server does not know", () => {
    expect(scheduleParams("extract", { ...PULL, mode: "sometimes" })).toEqual({
      ok: false,
      error: "a pull is either incremental or full",
    });
  });

  it("sends no params for the kinds whose server defaults are the useful ones", () => {
    // A profile with `{}` is the standardized corpus at tier 1 with exact
    // counts (profile_params.rs), which is the schedule worth having.
    for (const kind of ["profile", "run_all_incremental", "lake_maintain"]) {
      expect(scheduleParams(kind, PULL)).toEqual({ ok: true });
    }
  });
});
