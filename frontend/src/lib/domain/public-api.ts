/**
 * Where a customer calls the public API from, and the first call to make
 * (#1527, #1406).
 *
 * The contract's server is `https://api.dupezero.com` (`openapi.public.json`
 * `servers[0]`), a hostname the web app serves, forwarding only the public
 * operations with the caller's own key. Every origin the app is served on
 * answers `/v1` the same way, so:
 *
 * - **the app on the contract's apex** (prod, `https://dupezero.com`) points
 *   customers at the contract's hostname, the one the owner chose to keep
 *   permanent;
 * - **any other origin** (a dev namespace, the test tier's localhost) is its
 *   own API base, so a call copied there runs there.
 *
 * Shared by the server page that decides it and the view that shows it, so it
 * reads nothing and holds no credential.
 */

export const CONTRACT_API_BASE = "https://api.dupezero.com";

const SLUG = /^[a-z0-9][a-z0-9_-]*$/;

/** The API base for an app served at `appOrigin` (`ERWEB_PUBLIC_BASE_URL`). */
export function publicApiBase(appOrigin: string | undefined): string {
  if (!appOrigin) return CONTRACT_API_BASE;
  let app: URL;
  try {
    app = new URL(appOrigin);
  } catch {
    return CONTRACT_API_BASE;
  }
  const contract = new URL(CONTRACT_API_BASE);
  return contract.hostname === `api.${app.hostname}` ? CONTRACT_API_BASE : app.origin;
}

/** A dataset name fit to put in a path, or `null`. */
export function datasetSlug(value: unknown): string | null {
  return typeof value === "string" && SLUG.test(value) ? value : null;
}

/**
 * The first call: read the dataset (or, with none, the organization) back with
 * a key the reader holds. The key is only ever `$ER_API_KEY`: the command is
 * shown, copied and kept in screenshots, and a secret must be in none of them.
 */
export function firstCall(apiBase: string, org: string, dataset: string | null): string {
  const path = dataset ? `/v1/orgs/${org}/datasets/${dataset}` : `/v1/orgs/${org}`;
  return `curl --fail-with-body "${apiBase}${path}" \\\n  -H "Authorization: Bearer $ER_API_KEY"`;
}
