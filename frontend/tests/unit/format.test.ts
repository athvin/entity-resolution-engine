import { describe, expect, it } from "vitest";

import { attributeKind, attributeLabel } from "@/lib/domain/attributes";
import { survivorshipPhrase } from "@/lib/domain/config";
import { writebackTone } from "@/components/writeback/writeback-content";
import { jobKindLabel, RUN_KINDS } from "@/lib/domain/run-kinds";
import { attributeValue, relativeTime, shortId } from "@/lib/format";

const NOW = new Date("2026-11-29T12:00:00Z");

describe("relativeTime", () => {
  it.each([
    ["2026-11-29T11:59:30Z", "just now"],
    ["2026-11-29T11:59:00Z", "1 minute ago"],
    ["2026-11-29T11:56:00Z", "4 minutes ago"],
    ["2026-11-29T11:00:00Z", "1 hour ago"],
    ["2026-11-29T09:10:00Z", "2 hours ago"],
    ["2026-11-28T12:00:00Z", "yesterday"],
    ["2026-11-26T12:00:00Z", "3 days ago"],
    ["2026-11-22T12:00:00Z", "22 Nov 2026"],
    ["2026-09-23T06:03:00Z", "23 Sep 2026"],
    ["2025-12-31T23:00:00Z", "31 Dec 2025"],
  ])("%s reads %s", (iso, expected) => {
    expect(relativeTime(iso, NOW)).toBe(expected);
  });

  it("reads a future time as just now, never as a prediction", () => {
    expect(relativeTime("2026-11-29T12:03:00Z", NOW)).toBe("just now");
  });

  it("answers an em dash for anything that is not a timestamp", () => {
    expect(relativeTime(null, NOW)).toBe("—");
    expect(relativeTime(undefined, NOW)).toBe("—");
    expect(relativeTime("not a date", NOW)).toBe("—");
  });
});

describe("shortId", () => {
  it("keeps the tail, where two ULIDs from one afternoon differ", () => {
    expect(shortId("01jm0000000000000000000001")).toBe("00000001");
    expect(shortId("01jm0000000000000000000001")).not.toBe(shortId("01jm0000000000000000000002"));
  });

  it("returns a short id whole", () => {
    expect(shortId("C-5000")).toBe("C-5000");
  });

  it("takes a length", () => {
    expect(shortId("abcdefghij", 4)).toBe("ghij");
  });
});

describe("attributeLabel", () => {
  it("uses the descriptor's label for a known key", () => {
    expect(attributeLabel("phone_e164")).toBe("Phone");
    expect(attributeLabel("addr_number")).toBe("Street no.");
    expect(attributeLabel("company_name")).toBe("Company");
  });

  it("makes an unknown key readable without inventing a meaning", () => {
    expect(attributeLabel("loyalty_tier")).toBe("Loyalty tier");
    expect(attributeLabel("__x__")).toBe("X");
  });

  it("returns a key with nothing readable in it as it is", () => {
    expect(attributeLabel("___")).toBe("___");
    expect(attributeLabel("")).toBe("");
  });
});

describe("survivorshipPhrase", () => {
  it("says why a value won in plain words", () => {
    expect(survivorshipPhrase("source_priority")).toBe("the source you trust most");
    expect(survivorshipPhrase("most_complete")).toBe("the most complete value");
    expect(survivorshipPhrase("recency")).toBe(survivorshipPhrase("most_recent"));
  });

  it("answers null for a rule it does not know, never a guess", () => {
    expect(survivorshipPhrase("a_rule_from_next_year")).toBeNull();
  });
});

describe("attributeValue", () => {
  it("says a flag as yes or no", () => {
    expect(attributeValue("flag", "true", NOW)).toBe("yes");
    expect(attributeValue("flag", "false", NOW)).toBe("no");
  });

  it("reads a timestamp as a relative time", () => {
    expect(attributeValue("date", "2026-09-20T00:00:00Z", NOW)).toBe("20 Sep 2026");
    expect(attributeValue("date", "2026-11-29T11:00:00Z", NOW)).toBe("1 hour ago");
  });

  it("leaves a plain calendar date alone", () => {
    expect(attributeValue("date", "1970-01-01", NOW)).toBe("1970-01-01");
  });

  it("returns anything it does not recognise untouched", () => {
    expect(attributeValue("flag", "maybe", NOW)).toBe("maybe");
    expect(attributeValue("date", "2026-13-45Tnope", NOW)).toBe("2026-13-45Tnope");
    expect(attributeValue("text", "true", NOW)).toBe("true");
  });
});

describe("attributeKind", () => {
  it("knows the kinds the descriptors declare, and treats the rest as text", () => {
    expect(attributeKind("email_valid")).toBe("flag");
    expect(attributeKind("updated_at_source")).toBe("date");
    expect(attributeKind("given_name")).toBe("text");
    expect(attributeKind("loyalty_tier")).toBe("text");
  });
});

describe("jobKindLabel", () => {
  it("calls a run what the Run now menu calls it", () => {
    for (const entry of RUN_KINDS) expect(jobKindLabel(entry.kind)).toBe(entry.label);
  });

  it("names the kinds only the system starts", () => {
    expect(jobKindLabel("train")).toBe("Model training");
    expect(jobKindLabel("apply_corrections")).toBe("Apply decisions");
  });

  it("names the kinds a schedule starts the way the Schedules screen does", () => {
    expect(jobKindLabel("extract")).toBe("Salesforce pull");
    expect(jobKindLabel("profile")).toBe("Data profile");
    expect(jobKindLabel("lake_maintain")).toBe("Storage maintenance");
    expect(jobKindLabel("deliver")).toBe("Result delivery");
  });

  it("makes an unknown kind readable without inventing a name", () => {
    expect(jobKindLabel("rebuild_index")).toBe("Rebuild index");
    expect(jobKindLabel("___")).toBe("___");
  });
});

describe("writebackTone", () => {
  it.each([
    ["applied", "positive"],
    ["approved", "brand"],
    ["restoring", "brand"],
    ["rejected", "negative"],
    ["failed", "negative"],
    ["planned", "neutral"],
    ["superseded", "neutral"],
    ["a_status_from_next_year", "neutral"],
  ])("%s is %s", (status, tone) => {
    expect(writebackTone(status)).toBe(tone);
  });
});
