import { upstreamFetch } from "@/lib/bff/upstream";

/** The public estimate uses Rust even when the website handles this URL. */
export async function POST(request: Request) {
  try {
    const response = await upstreamFetch({
      path: "/api/pricing/estimate",
      method: "POST",
      authorization: null,
      contentType: request.headers.get("content-type") ?? undefined,
      body: request.body ?? undefined,
    });
    const headers = new Headers({ "Cache-Control": "no-store" });
    const contentType = response.headers.get("content-type");
    if (contentType) headers.set("Content-Type", contentType);
    return new Response(response.body, { status: response.status, headers });
  } catch {
    return new Response(null, { status: 503, headers: { "Cache-Control": "no-store" } });
  }
}
