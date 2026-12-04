import { forwardPublicApi } from "@/lib/bff/public-api";

/**
 * The public API (#1527): every `/v1/…` request on `api.dupezero.com`, checked
 * against the public contract and forwarded with the caller's own key. The
 * whole policy is in `forwardPublicApi`; see that module for why it is an
 * allowlist and what it never forwards.
 */
export const dynamic = "force-dynamic";

export function GET(request: Request): Promise<Response> {
  return forwardPublicApi(request);
}
export function POST(request: Request): Promise<Response> {
  return forwardPublicApi(request);
}
export function PUT(request: Request): Promise<Response> {
  return forwardPublicApi(request);
}
export function PATCH(request: Request): Promise<Response> {
  return forwardPublicApi(request);
}
export function DELETE(request: Request): Promise<Response> {
  return forwardPublicApi(request);
}
