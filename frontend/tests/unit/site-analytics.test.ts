import { NextRequest } from "next/server";
import { expect, it, vi } from "vitest";

import { POST } from "@/app/api/site-analytics/route";
import { PRIVACY_COOKIE } from "@/lib/site/privacy-choices";
import { ANALYTICS_HEADER } from "@/lib/site/analytics";

it("logs only the public page when Next supplies a stream for an empty POST", () => {
  const log = vi.spyOn(console, "info").mockImplementation(() => undefined);
  try {
    const request = new NextRequest("https://dupezero.com/api/site-analytics", {
      method: "POST",
      headers: {
        cookie: `${PRIVACY_COOKIE}=essential+pages`,
        "sec-fetch-site": "same-origin",
        [ANALYTICS_HEADER]: "/pricing",
        referer: "https://dupezero.com/pricing?campaign=example",
      },
      body: "",
    });
    expect(request.body).not.toBeNull();
    expect(POST(request).status).toBe(204);
    expect(log.mock.calls).toEqual([["marketing.page_view /pricing"]]);
  } finally {
    log.mockRestore();
  }
});
