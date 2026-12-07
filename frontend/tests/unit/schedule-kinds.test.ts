import { describe, expect, it } from "vitest";

import { jobKindLabel } from "@/lib/domain/run-kinds";
import { SCHEDULE_KINDS, describeSchedule, scheduleParams } from "@/lib/domain/schedule-kinds";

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

describe("describeSchedule", () => {
  const CONNECTIONS = [
    { id: "c1", name: "Acme production" },
    { id: "c2", name: "Acme sandbox" },
  ];
  const pull = (overrides: Record<string, unknown> = {}) => ({
    connection_id: "c1",
    object: "Account",
    source: "crm",
    mode: "incremental",
    ...overrides,
  });

  it("says what a pull pulls, naming its connection", () => {
    expect(describeSchedule("extract", pull(), CONNECTIONS)).toBe(
      "Account from Acme production into crm",
    );
  });

  it("tells two pulls on one dataset apart (#1648)", () => {
    const contact = describeSchedule(
      "extract",
      pull({ object: "Contact", connection_id: "c2" }),
      CONNECTIONS,
    );
    expect(contact).toBe("Contact from Acme sandbox into crm");
    expect(contact).not.toBe(describeSchedule("extract", pull(), CONNECTIONS));
  });

  it("says when a pull takes every record rather than the changes", () => {
    expect(describeSchedule("extract", pull({ mode: "full" }), CONNECTIONS)).toBe(
      "Account from Acme production into crm, every record each time",
    );
  });

  it("leaves the connection out until the list has loaded, never printing an id", () => {
    expect(describeSchedule("extract", pull(), null)).toBe("Account into crm");
  });

  it("calls a connection the list no longer carries unlisted", () => {
    expect(describeSchedule("extract", pull({ connection_id: "gone" }), CONNECTIONS)).toBe(
      "Account from an unlisted connection into crm",
    );
  });

  it("says nothing for a pull missing what it would say", () => {
    expect(describeSchedule("extract", pull({ object: "  " }), CONNECTIONS)).toBeNull();
    expect(describeSchedule("extract", {}, CONNECTIONS)).toBeNull();
    expect(describeSchedule("extract", undefined, CONNECTIONS)).toBeNull();
  });

  it("names a profile's subject only when it is not the default", () => {
    expect(describeSchedule("profile", {}, null)).toBeNull();
    expect(describeSchedule("profile", { subject: "standardized" }, null)).toBeNull();
    expect(describeSchedule("profile", { subject: "golden" }, null)).toBe("Golden records");
    expect(describeSchedule("profile", { subject: "raw", source: "crm" }, null)).toBe(
      "Raw crm deliveries",
    );
    expect(describeSchedule("profile", { subject: "raw" }, null)).toBe("Raw deliveries");
  });

  it("adds nothing to the kinds whose params are not their meaning", () => {
    for (const kind of ["run_all_full", "run_all_incremental", "correct", "lake_maintain"]) {
      expect(describeSchedule(kind, { skip_ingest: true }, CONNECTIONS)).toBeNull();
    }
  });
});
