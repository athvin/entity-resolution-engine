import type { NextResponse } from "next/server";
import { afterEach, describe, expect, it, vi } from "vitest";

import { POST as csp } from "@/app/api/csp-report/route";
import { POST as telemetry } from "@/app/api/telemetry/route";

vi.mock("@/lib/bff/proxy", () => ({
  requireIdentity: vi
    .fn()
    .mockResolvedValue({ user: { id: "account-42" }, sessionId: "session-42" }),
  respond: (run: () => Promise<NextResponse>) => run(),
}));

afterEach(() => vi.restoreAllMocks());

describe("privacy boundaries at log ingestion", () => {
  it("keeps only recognised CSP directives from both browser reporting formats", async () => {
    const log = vi.spyOn(console, "warn").mockImplementation(() => {});
    const exampleUrl = "/reset/example-link";
    for (const body of [
      { "csp-report": { "document-uri": exampleUrl, "violated-directive": "script-src" } },
      [
        {
          body: {
            documentURL: exampleUrl,
            effectiveDirective: "script-src",
            sample: "example form content",
          },
        },
        { body: { effectiveDirective: exampleUrl } },
      ],
    ]) {
      await csp(
        new Request("https://site.example/api/csp-report", {
          method: "POST",
          body: JSON.stringify(body),
        }),
      );
    }
    expect(log.mock.calls).toEqual([
      ["csp-report:", ["script-src"]],
      ["csp-report:", ["script-src"]],
    ]);
  });

  it("logs analytics only after opt-in and omits direct account and session identifiers", async () => {
    const log = vi.spyOn(console, "info").mockImplementation(() => {});
    const body = JSON.stringify({
      interactions: [
        {
          action: "run.start",
          source: "keyboard",
          at: 123,
          traceparent: "00-1234567890abcdef1234567890abcdef-1234567890abcdef-01",
          text: "form entry",
        },
      ],
    });
    const send = (cookie: string) =>
      telemetry(
        new Request("https://site.example/api/telemetry", {
          method: "POST",
          headers: { cookie },
          body,
        }),
      );
    for (const choice of [
      "",
      "er_privacy_v1=essential",
      "er_privacy_v1=dataset",
      "er_privacy_v1=bogus",
    ])
      await send(choice);
    expect(log).not.toHaveBeenCalled();
    await send("er_privacy_v1=analytics");
    expect(log).toHaveBeenCalledTimes(1);
    expect(log.mock.calls[0]?.[0]).toContain("run.start");
    expect(log.mock.calls[0]?.[0]).not.toMatch(/account-42|session-42|form entry/);
  });
});
