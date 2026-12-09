import type { NextResponse } from "next/server";

import { signInMethodsRequest } from "@/lib/bff/identities";
import { respond } from "@/lib/bff/proxy";

function signInMethods(request: Request): Promise<NextResponse> {
  return respond(() => signInMethodsRequest(request));
}

export { signInMethods as GET, signInMethods as DELETE };
