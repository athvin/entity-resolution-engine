import type { NextRequest } from "next/server";

import { allowsPageCounts } from "@/lib/site/privacy-choices";
import { ANALYTICS_HEADER } from "@/lib/site/analytics";
import { MARKETING_PATHS } from "@/lib/site/routes";

/** One countable event in the container log. Only a known public page can reach the log. */
export function POST(request: NextRequest): Response {
  if (
    request.headers.get("sec-fetch-site") !== "same-origin" ||
    !allowsPageCounts(request.headers.get("cookie") ?? "")
  ) {
    return new Response(null, { status: 403 });
  }
  const page = request.headers.get(ANALYTICS_HEADER);
  // Next can supply a stream even for an empty POST. We never consume a body.
  if (!page || !MARKETING_PATHS.includes(page)) {
    return new Response(null, { status: 400 });
  }
  console.info(`marketing.page_view ${page}`);
  return new Response(null, { status: 204 });
}
