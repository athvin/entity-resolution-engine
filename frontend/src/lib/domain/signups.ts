/**
 * The staff Sign-ups view (#1846): who signed up, how, and for which
 * workspace. Client-safe, so the screen and the BFF read one definition of
 * the filter, the page and a row.
 *
 * It shows only what is already stored — the account, its sign-in methods,
 * its memberships and its product-update choice (#1847). Nothing here collects
 * anything new.
 */

import type { OrgRole } from "@/lib/auth/types";

export const SIGNUPS_PAGE_SIZE = 50;

/** The most rows one CSV export carries; a wider filter is refused, not cut. */
export const SIGNUPS_EXPORT_MAX = 10_000;

/** The sign-in method a password account has, beside the identity providers. */
export const PASSWORD_METHOD = "password";

/**
 * Mailbox providers whose domain says nothing about where a person works.
 * Deliberately small: a domain missing from it reads as a company, which is
 * the cheaper mistake for a staff list a person reads.
 */
export const CONSUMER_EMAIL_DOMAINS: ReadonlySet<string> = new Set([
  "gmail.com",
  "googlemail.com",
  "outlook.com",
  "hotmail.com",
  "live.com",
  "yahoo.com",
  "icloud.com",
  "me.com",
  "proton.me",
  "protonmail.com",
  "aol.com",
]);

/**
 * The company a person signed up from: Google's hosted domain (`hd`) when an
 * identity carried one — Google asserts it for a Workspace account — otherwise
 * the email's domain, unless that is a consumer mailbox. Null when neither
 * says anything.
 */
export function companyDomain(
  email: string,
  hostedDomains: readonly (string | null)[] = [],
): string | null {
  const hosted = hostedDomains.find((hd): hd is string => typeof hd === "string" && hd !== "");
  if (hosted) return hosted.toLowerCase();
  const at = email.lastIndexOf("@");
  if (at < 1 || at === email.length - 1) return null;
  const domain = email.slice(at + 1).toLowerCase();
  return CONSUMER_EMAIL_DOMAINS.has(domain) ? null : domain;
}

export interface SignupFilter {
  /** Signed up on or after this UTC day (`YYYY-MM-DD`). */
  readonly from: string | null;
  /** Signed up on or before this UTC day (`YYYY-MM-DD`), inclusive. */
  readonly to: string | null;
  /** A sign-in method: an identity provider, or `password`. */
  readonly provider: string | null;
  /** Only people who asked for product updates. */
  readonly optedIn: boolean;
}

export const NO_FILTER: SignupFilter = { from: null, to: null, provider: null, optedIn: false };

const DAY = /^\d{4}-\d{2}-\d{2}$/;
const PROVIDER = /^[a-z][a-z0-9_-]{0,31}$/;

/** A real calendar day, or null — `2026-02-31` is not one. */
function day(value: string | null): string | null {
  if (value === null || !DAY.test(value)) return null;
  const parsed = new Date(`${value}T00:00:00Z`);
  return Number.isNaN(parsed.getTime()) || parsed.toISOString().slice(0, 10) !== value
    ? null
    : value;
}

/** Read a filter from a query string. Anything malformed is simply not a filter. */
export function parseSignupFilter(params: URLSearchParams): SignupFilter {
  const provider = params.get("provider");
  const optedIn = params.get("opted_in");
  return {
    from: day(params.get("from")),
    to: day(params.get("to")),
    provider: provider !== null && PROVIDER.test(provider) ? provider : null,
    optedIn: optedIn === "1" || optedIn === "true",
  };
}

/** The query string for a filter (and a page), as `parseSignupFilter` reads it. */
export function signupQuery(filter: SignupFilter, page?: number): URLSearchParams {
  const params = new URLSearchParams();
  if (filter.from) params.set("from", filter.from);
  if (filter.to) params.set("to", filter.to);
  if (filter.provider) params.set("provider", filter.provider);
  if (filter.optedIn) params.set("opted_in", "1");
  if (page !== undefined && page > 1) params.set("page", String(page));
  return params;
}

/** A 1-based page number; anything else is page 1. */
export function parsePage(params: URLSearchParams): number {
  const raw = params.get("page");
  if (raw === null || !/^\d{1,6}$/.test(raw)) return 1;
  return Math.max(1, Number(raw));
}

/** The filter as the export's audit row records it: only what was set. */
export function filterForAudit(filter: SignupFilter): Record<string, string | boolean> {
  const out: Record<string, string | boolean> = {};
  if (filter.from) out.from = filter.from;
  if (filter.to) out.to = filter.to;
  if (filter.provider) out.provider = filter.provider;
  if (filter.optedIn) out.opted_in = true;
  return out;
}

export interface SignupWorkspace {
  org: string;
  /** The workspace's display name when the app registered it. */
  name: string | null;
  role: OrgRole;
}

/** One person, as `GET /api/admin/signups` returns them. */
export interface SignupRow {
  id: string;
  email: string;
  display_name: string;
  /** Sign-in methods: identity providers, plus `password` when one is set. */
  providers: string[];
  company_domain: string | null;
  workspaces: SignupWorkspace[];
  created_at: string;
  /** The latest Google sign-in or session start we still hold; null if none. */
  last_sign_in_at: string | null;
  /** When they asked for product updates; null when they have not (#1847). */
  marketing_opt_in_at: string | null;
}

export interface SignupsPage {
  rows: SignupRow[];
  total: number;
  page: number;
  page_size: number;
  /** Every sign-in method in use, for the provider filter. */
  providers: string[];
}

/** "1–50 of 123", or the honest sentence for nothing. */
export function pageSummary(page: number, pageSize: number, total: number): string {
  if (total === 0) return "No one";
  const first = (page - 1) * pageSize + 1;
  if (first > total) return `${String(total)} ${total === 1 ? "person" : "people"}`;
  const last = Math.min(total, page * pageSize);
  return `${String(first)}–${String(last)} of ${String(total)}`;
}

export function pageCount(pageSize: number, total: number): number {
  return Math.max(1, Math.ceil(total / pageSize));
}
