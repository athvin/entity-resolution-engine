import type { NextResponse } from "next/server";

import { impersonationRequest } from "@/lib/bff/impersonation";
import { respond } from "@/lib/bff/proxy";

function changeView(request: Request): Promise<NextResponse> {
  return respond(() => impersonationRequest(request));
}

export { changeView as POST, changeView as DELETE };
