import { describe, expect, it, vi } from "vitest";

import { POST } from "@/app/api/pricing/estimate/route";
import { upstreamFetch } from "@/lib/bff/upstream";

vi.mock("@/lib/bff/upstream", () => ({ upstreamFetch: vi.fn() }));

describe("the pricing compatibility route", () => {
  it("keeps the estimate anonymous and passes the Rust result through", async () => {
    const payload = { quote: { records: 201, term: "yearly", support: false } };
    const request = new Request("http://localhost/api/pricing/estimate", {
      method: "POST",
      headers: { "Content-Type": "application/json", Cookie: "session=fixture" },
      body: JSON.stringify(payload),
    });
    const quote = { quote: { status: "priced", records: 201 }, savings: null };
    vi.mocked(upstreamFetch).mockResolvedValueOnce(Response.json(quote));
    const response = await POST(request);

    expect(upstreamFetch).toHaveBeenCalledWith({
      path: "/api/pricing/estimate",
      method: "POST",
      authorization: null,
      contentType: "application/json",
      body: request.body,
    });
    expect(response.headers.get("Cache-Control")).toBe("no-store");
    expect(await response.json()).toEqual(quote);
  });
});
