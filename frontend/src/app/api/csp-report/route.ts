import { NextResponse } from "next/server";

/** Public so a browser can report a violation on the sign-in page. Only directive names enter logs. */

/** Browsers post a few hundred bytes. 16 KiB is slack, not a budget. */
const MAX_BYTES = 16 * 1024;

const DIRECTIVES = new Set([
  "default-src",
  "script-src",
  "script-src-elem",
  "script-src-attr",
  "style-src",
  "style-src-elem",
  "style-src-attr",
  "img-src",
  "font-src",
  "connect-src",
  "frame-src",
  "frame-ancestors",
  "object-src",
  "base-uri",
  "form-action",
  "worker-src",
  "media-src",
  "manifest-src",
]);

export async function POST(request: Request): Promise<NextResponse> {
  const length = Number(request.headers.get("content-length") ?? "0");
  if (length > MAX_BYTES) {
    return new NextResponse(null, { status: 413 });
  }

  let body: string;
  try {
    body = await request.text();
  } catch {
    return new NextResponse(null, { status: 204 });
  }

  if (body.length > MAX_BYTES) {
    return new NextResponse(null, { status: 413 });
  }

  // Browser reports may contain a full reset URL, referrer or code sample.
  // Keep only recognised policy directives, once per batch.
  try {
    const parsed = JSON.parse(body) as
      | {
          "csp-report"?: { "effective-directive"?: string; "violated-directive"?: string };
        }
      | ({ body?: { effectiveDirective?: string } } | null)[]
      | null;
    const legacy = Array.isArray(parsed) ? undefined : parsed?.["csp-report"];
    const reported = Array.isArray(parsed)
      ? parsed.map((entry) => entry?.body?.effectiveDirective)
      : [legacy?.["effective-directive"] ?? legacy?.["violated-directive"]];
    const directives = [
      ...new Set(reported.filter((value) => typeof value === "string" && DIRECTIVES.has(value))),
    ];
    if (directives.length > 0) console.warn("csp-report:", directives);
  } catch {
    // Discard malformed reports without copying their contents to the log.
  }

  // 204: the reporting spec ignores the response body, and returning one would
  // only invite someone to probe this endpoint for behavior.
  return new NextResponse(null, { status: 204 });
}
