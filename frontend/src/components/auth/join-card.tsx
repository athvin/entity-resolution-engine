"use client";

import { useEffect, useState } from "react";
import Link from "next/link";

import { AuthFrame } from "@/components/shell/auth-frame";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { bffFetch, BffRequestError } from "@/lib/api/client";

/** The shape `joinableInvites` returns; restated because this is a client file. */
export interface JoinInvite {
  invite_id: string;
  org: string;
  org_name: string;
  role: "viewer" | "steward" | "admin";
  invited_by: string;
  expires_at: string;
}

/**
 * /join's card (#1400): the workspaces waiting for this Google account, each
 * pre-ticked, and one Join. With only expired invites it says so and who to
 * ask, and offers founding a workspace instead as the smaller option.
 */
export function JoinCard({
  email,
  live,
  expired,
  canFound,
}: {
  email: string;
  live: JoinInvite[];
  expired: JoinInvite[];
  canFound: boolean;
}) {
  const [chosen, setChosen] = useState<Set<string>>(() => new Set(live.map((i) => i.invite_id)));
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Disabled until hydrated: a press before React attaches the handler would
  // do nothing at all, and nothing on the page would say so.
  const [hydrated, setHydrated] = useState(false);
  useEffect(() => {
    setHydrated(true);
  }, []);

  async function join() {
    setPending(true);
    setError(null);
    try {
      const result = await bffFetch<{ ok: boolean; redirect: string }>("/api/auth/join", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ invite_ids: [...chosen] }),
      });
      // A fresh document request across the authentication boundary, as /login does.
      window.location.assign(result.redirect);
    } catch (cause) {
      setError(cause instanceof BffRequestError ? cause.message : "that did not work — try again");
      setPending(false);
    }
  }

  const single = live.length === 1 ? live[0] : undefined;
  const lapsed = expired[0];

  return (
    <AuthFrame>
      <Card className="w-full max-w-sm" data-testid="join-card">
        <CardHeader className="space-y-2 text-center">
          <CardTitle className="text-2xl">
            {live.length > 0 ? "Join your team" : "Your invite expired"}
          </CardTitle>
          <CardDescription data-testid="join-summary">
            {single
              ? `You're joining ${single.org_name} as ${single.role}, invited by ${single.invited_by}.`
              : live.length > 1
                ? `Choose the workspaces to join as ${email}.`
                : lapsed
                  ? `Your invite to ${lapsed.org_name} expired — ask ${lapsed.invited_by} to resend it.`
                  : `No invitations are waiting for ${email}.`}
          </CardDescription>
        </CardHeader>
        <CardContent className="grid gap-4">
          {live.length > 1 && (
            <fieldset className="grid gap-2" data-testid="join-choices">
              <legend className="sr-only">Workspaces to join</legend>
              {live.map((invite) => (
                <label
                  key={invite.invite_id}
                  className="flex min-h-11 items-center gap-3 text-sm"
                  data-testid="join-choice"
                >
                  <input
                    type="checkbox"
                    className="size-4"
                    checked={chosen.has(invite.invite_id)}
                    onChange={(event) => {
                      const next = new Set(chosen);
                      if (event.target.checked) next.add(invite.invite_id);
                      else next.delete(invite.invite_id);
                      setChosen(next);
                    }}
                  />
                  <span>
                    {invite.org_name} as {invite.role}
                    <span className="text-muted-foreground"> · invited by {invite.invited_by}</span>
                  </span>
                </label>
              ))}
            </fieldset>
          )}
          {live.length > 0 && (
            <Button
              className="w-full"
              disabled={!hydrated || pending || chosen.size === 0}
              onClick={() => void join()}
              data-testid="join-submit"
            >
              {pending ? "Joining…" : "Join"}
            </Button>
          )}
          {error && (
            <p className="text-negative text-sm" role="alert" data-testid="join-error">
              {error}
            </p>
          )}
          {live.length === 0 && canFound && (
            <p className="text-center text-sm">
              <Link
                href="/welcome"
                className="text-muted-foreground underline underline-offset-4"
                data-testid="join-found-instead"
              >
                Create my own workspace instead
              </Link>
            </p>
          )}
          <p className="text-center text-sm">
            <Link href="/login" className="text-brand-ink underline underline-offset-4">
              Back to sign in
            </Link>
          </p>
        </CardContent>
      </Card>
    </AuthFrame>
  );
}
