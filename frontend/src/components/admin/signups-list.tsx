"use client";

import { useState } from "react";
import { Download } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Skeleton } from "@/components/ui/skeleton";
import { BffRequestError } from "@/lib/api/client";
import {
  NO_FILTER,
  pageCount,
  pageSummary,
  signupQuery,
  type SignupFilter,
  type SignupRow,
} from "@/lib/domain/signups";
import { relativeTime } from "@/lib/format";
import { useAdminSignups } from "@/lib/query/admin";
import { useNow } from "@/lib/use-now";

/** A sign-in method as a person reads it: `google` → "Google". */
function methodLabel(method: string): string {
  return method.charAt(0).toUpperCase() + method.slice(1);
}

function When({ iso, now }: { iso: string | null; now: Date }) {
  if (iso === null) return <span className="text-muted-foreground">—</span>;
  return (
    <time dateTime={iso} title={iso}>
      {relativeTime(iso, now)}
    </time>
  );
}

const SELECT =
  "border-input bg-background h-11 rounded-md border px-3 text-sm lg:h-9 focus-visible:ring-ring focus-visible:ring-2 focus-visible:outline-none";

/**
 * /admin/signups (#1846): who signed up, how, and for which workspace —
 * newest first, filtered and paged on the server, and exportable as CSV.
 *
 * Staff only: the console's layout and the route's own guard both say so. The
 * export is a plain link to the BFF, which writes an audit row for every file
 * it serves.
 */
export function SignupsList() {
  const [filter, setFilter] = useState<SignupFilter>(NO_FILTER);
  const [page, setPage] = useState(1);
  const signups = useAdminSignups(filter, page);
  const now = useNow();

  function change(next: Partial<SignupFilter>) {
    setFilter((previous) => ({ ...previous, ...next }));
    setPage(1);
  }

  const data = signups.data;
  const filtered =
    filter.from !== null || filter.to !== null || filter.provider !== null || filter.optedIn;
  const exportQuery = signupQuery(filter).toString();
  const exportHref = `/api/admin/signups/export${exportQuery ? `?${exportQuery}` : ""}`;
  const pages = data ? pageCount(data.page_size, data.total) : 1;
  const failure =
    signups.error instanceof BffRequestError
      ? signups.error.message
      : signups.error
        ? "the sign-ups did not load — try again"
        : null;

  return (
    <div className="flex flex-col gap-4" data-testid="signups-page">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div className="grid gap-1">
          <h1 className="text-xl font-semibold lg:text-2xl">Sign-ups</h1>
          <p className="text-muted-foreground text-sm">
            Everyone with an account, newest first, and how they sign in.
          </p>
        </div>
        <Button asChild variant="outline">
          <a href={exportHref} download data-testid="signups-export">
            <Download /> Export CSV
          </a>
        </Button>
      </div>

      <form
        className="flex flex-wrap items-end gap-3"
        aria-label="Filter sign-ups"
        onSubmit={(event) => {
          event.preventDefault();
        }}
      >
        <div className="grid gap-1.5">
          <Label htmlFor="signups-from">Signed up from</Label>
          <Input
            id="signups-from"
            type="date"
            className="w-44"
            value={filter.from ?? ""}
            onChange={(event) => {
              change({ from: event.target.value || null });
            }}
            data-testid="signups-from"
          />
        </div>
        <div className="grid gap-1.5">
          <Label htmlFor="signups-to">to</Label>
          <Input
            id="signups-to"
            type="date"
            className="w-44"
            value={filter.to ?? ""}
            onChange={(event) => {
              change({ to: event.target.value || null });
            }}
            data-testid="signups-to"
          />
        </div>
        <div className="grid gap-1.5">
          <Label htmlFor="signups-provider">Sign-in method</Label>
          <select
            id="signups-provider"
            className={SELECT}
            value={filter.provider ?? ""}
            onChange={(event) => {
              change({ provider: event.target.value || null });
            }}
            data-testid="signups-provider"
          >
            <option value="">Any</option>
            {(data?.providers ?? []).map((provider) => (
              <option key={provider} value={provider}>
                {methodLabel(provider)}
              </option>
            ))}
          </select>
        </div>
        <label className="flex min-h-11 items-center gap-2 text-sm lg:min-h-9">
          <input
            type="checkbox"
            className="accent-brand-ink size-4"
            checked={filter.optedIn}
            onChange={(event) => {
              change({ optedIn: event.target.checked });
            }}
            data-testid="signups-opted-in"
          />
          Opted in to product updates only
        </label>
        {filtered && (
          <Button
            type="button"
            variant="ghost"
            onClick={() => {
              setFilter(NO_FILTER);
              setPage(1);
            }}
            data-testid="signups-clear"
          >
            Clear filters
          </Button>
        )}
      </form>

      {failure ? (
        <p className="text-negative text-sm" role="alert" data-testid="signups-error">
          {failure}
        </p>
      ) : !data ? (
        <Skeleton className="h-48 w-full" />
      ) : data.rows.length === 0 ? (
        <Card>
          <CardContent
            className="text-muted-foreground p-8 text-center text-sm"
            data-testid="signups-empty"
          >
            {filtered
              ? "No sign-ups match these filters — widen the dates or clear a filter."
              : "No sign-ups yet — they appear here as people create accounts."}
          </CardContent>
        </Card>
      ) : (
        <Card>
          <CardContent className="overflow-x-auto p-0">
            <table className="w-full min-w-[64rem] text-sm" data-testid="signups-table">
              <caption className="sr-only">Sign-ups, newest first</caption>
              <thead>
                <tr className="text-muted-foreground border-b text-left text-xs uppercase">
                  <th scope="col" className="px-4 py-2.5 font-medium">
                    Email
                  </th>
                  <th scope="col" className="px-4 py-2.5 font-medium">
                    Name
                  </th>
                  <th scope="col" className="px-4 py-2.5 font-medium">
                    Sign-in
                  </th>
                  <th scope="col" className="px-4 py-2.5 font-medium">
                    Company
                  </th>
                  <th scope="col" className="px-4 py-2.5 font-medium">
                    Workspaces
                  </th>
                  <th scope="col" className="px-4 py-2.5 font-medium">
                    Joined
                  </th>
                  <th
                    scope="col"
                    className="px-4 py-2.5 font-medium"
                    title="The latest Google sign-in, or the newest session still held"
                  >
                    Last sign-in
                  </th>
                  <th scope="col" className="px-4 py-2.5 font-medium">
                    Product updates
                  </th>
                </tr>
              </thead>
              <tbody>
                {data.rows.map((row) => (
                  <SignupLine key={row.id} row={row} now={now} />
                ))}
              </tbody>
            </table>
          </CardContent>
        </Card>
      )}

      {data && data.total > 0 && (
        <nav
          className="flex flex-wrap items-center justify-between gap-3"
          aria-label="Sign-up pages"
        >
          <p className="text-muted-foreground text-sm tabular-nums" data-testid="signups-summary">
            {pageSummary(data.page, data.page_size, data.total)}
          </p>
          <div className="flex items-center gap-2">
            <Button
              variant="outline"
              disabled={page <= 1 || signups.isFetching}
              onClick={() => {
                setPage((current) => Math.max(1, current - 1));
              }}
              data-testid="signups-previous"
            >
              Previous
            </Button>
            <span className="text-muted-foreground text-sm tabular-nums">
              Page {page} of {pages}
            </span>
            <Button
              variant="outline"
              disabled={page >= pages || signups.isFetching}
              onClick={() => {
                setPage((current) => current + 1);
              }}
              data-testid="signups-next"
            >
              Next
            </Button>
          </div>
        </nav>
      )}
    </div>
  );
}

function SignupLine({ row, now }: { row: SignupRow; now: Date }) {
  return (
    <tr
      className="border-b align-top last:border-0"
      data-testid="signup-row"
      data-email={row.email}
    >
      <td className="px-4 py-2.5 font-mono text-xs break-all">{row.email}</td>
      <td className="px-4 py-2.5">{row.display_name}</td>
      <td className="px-4 py-2.5">
        {row.providers.length === 0 ? (
          <span className="text-muted-foreground">—</span>
        ) : (
          row.providers.map(methodLabel).join(", ")
        )}
      </td>
      <td className="px-4 py-2.5">
        {row.company_domain ?? <span className="text-muted-foreground">—</span>}
      </td>
      <td className="px-4 py-2.5">
        {row.workspaces.length === 0 ? (
          <span className="text-muted-foreground">—</span>
        ) : (
          <ul className="grid gap-0.5">
            {row.workspaces.map((workspace) => (
              <li key={workspace.org} title={workspace.org}>
                {workspace.name ?? workspace.org}
                <span className="text-muted-foreground"> · {workspace.role}</span>
              </li>
            ))}
          </ul>
        )}
      </td>
      <td className="px-4 py-2.5 whitespace-nowrap tabular-nums">
        <When iso={row.created_at} now={now} />
      </td>
      <td className="px-4 py-2.5 whitespace-nowrap tabular-nums">
        <When iso={row.last_sign_in_at} now={now} />
      </td>
      <td className="px-4 py-2.5 whitespace-nowrap" data-testid="signup-opt-in">
        {row.marketing_opt_in_at === null ? (
          <span className="text-muted-foreground">No</span>
        ) : (
          <>
            Yes <span className="text-muted-foreground">· since </span>
            <When iso={row.marketing_opt_in_at} now={now} />
          </>
        )}
      </td>
    </tr>
  );
}
