"use client";

import { useEffect, useRef, useState } from "react";
import Link from "next/link";

import { FrontDoorFrame } from "@/components/auth/front-door/front-door-frame";
import { JoinStage } from "@/components/auth/front-door/join-stage";
import { ProductUpdatesCheckbox } from "@/components/auth/product-updates-checkbox";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { bffFetch, BffRequestError } from "@/lib/api/client";
import { useInputModality } from "@/lib/use-input-modality";
import { useMotionAllowed } from "@/lib/use-motion";

/** The shape `joinableInvites` returns; restated because this is a client file. */
export interface JoinInvite {
  invite_id: string;
  org: string;
  org_name: string;
  role: "viewer" | "steward" | "admin";
  invited_by: string;
  expires_at: string;
}

/** One line on what each role can do, in the words the owner chose (#1403). */
export const ROLE_LINE: Record<JoinInvite["role"], string> = {
  viewer: "see results and records",
  steward: "review and decide matches",
  admin: "configure, invite and manage keys",
};

/** How long the records take to make room before the page moves on. */
const SHUFFLE_MS = 900;

/**
 * /join (#1400, the scene #1403): step into a living workspace. Four beats —
 * the invite (workspace, role, who invited you), one line on what the role
 * can do, Join, and landing in the workspace — beside the workspace's records,
 * which make room for the newcomer once the server has confirmed the join.
 *
 * The shuffle waits for the server, never the click: it shows a membership
 * that exists. It travels only for a pointer press with motion allowed;
 * Enter or Space, or reduced motion, lands straight away.
 *
 * With several invites each is listed, pre-ticked; with only expired ones it
 * says so and who to ask, and offers founding a workspace as the smaller
 * option.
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
  // Product-update email (#1847): off until the person ticks it.
  const [updates, setUpdates] = useState(false);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [joined, setJoined] = useState<{ moving: boolean } | null>(null);
  // Disabled until hydrated: a press before React attaches the handler would
  // do nothing at all, and nothing on the page would say so.
  const [hydrated, setHydrated] = useState(false);
  const modality = useInputModality();
  const motionAllowed = useMotionAllowed();
  const leaving = useRef<number | null>(null);
  useEffect(() => {
    setHydrated(true);
    return () => {
      if (leaving.current !== null) window.clearTimeout(leaving.current);
    };
  }, []);

  async function join() {
    const moving = motionAllowed && modality.current === "pointer";
    setPending(true);
    setError(null);
    try {
      const result = await bffFetch<{ ok: boolean; redirect: string }>("/api/auth/join", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ invite_ids: [...chosen], marketing_opt_in: updates }),
      });
      setJoined({ moving });
      // A fresh document request across the authentication boundary, as /login
      // does — after the records have made room, when they were seen to.
      leaving.current = window.setTimeout(
        () => {
          window.location.assign(result.redirect);
        },
        moving ? SHUFFLE_MS : 0,
      );
    } catch (cause) {
      setError(cause instanceof BffRequestError ? cause.message : "that did not work — try again");
      setPending(false);
    }
  }

  const single = live.length === 1 ? live[0] : undefined;
  const first = live[0] ?? expired[0];
  const lapsed = expired[0];

  return (
    <FrontDoorFrame
      door="join"
      stage={
        <JoinStage
          workspace={first?.org_name ?? "Your team's workspace"}
          role={single?.role ?? first?.role ?? "member"}
          initial={email.slice(0, 1).toUpperCase()}
          joined={joined !== null}
          moving={joined?.moving ?? false}
        />
      }
    >
      <Card className="w-full max-w-sm" data-testid="join-card">
        <CardHeader className="space-y-2 text-center">
          <CardTitle className="text-2xl">
            <h1>{live.length > 0 ? "Join your team" : "Your invite expired"}</h1>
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
          {single && (
            <p className="rounded-md border p-3 text-sm" data-testid="join-role-line">
              As {single.role === "admin" ? "an" : "a"} {single.role} you can{" "}
              {ROLE_LINE[single.role]}.
            </p>
          )}
          {live.length > 1 && (
            <fieldset className="grid gap-2" data-testid="join-choices">
              <legend className="sr-only">Workspaces to join</legend>
              {live.map((invite) => (
                <label
                  key={invite.invite_id}
                  className="flex min-h-11 items-start gap-3 text-sm"
                  data-testid="join-choice"
                >
                  <input
                    type="checkbox"
                    className="accent-brand-ink mt-0.5 size-4"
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
                    <span className="text-muted-foreground block">
                      You can {ROLE_LINE[invite.role]}.
                    </span>
                  </span>
                </label>
              ))}
            </fieldset>
          )}
          {live.length > 0 && (
            <ProductUpdatesCheckbox checked={updates} onChange={setUpdates} testId="join-updates" />
          )}
          {live.length > 0 && (
            <Button
              className="w-full"
              disabled={!hydrated || pending || chosen.size === 0}
              onClick={() => void join()}
              data-testid="join-submit"
            >
              {joined ? "Joined" : pending ? "Joining…" : "Join"}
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
                className="text-muted-foreground inline-flex min-h-11 items-center underline underline-offset-4"
                data-testid="join-found-instead"
              >
                Create my own workspace instead
              </Link>
            </p>
          )}
          <p className="text-center text-sm">
            <Link
              href="/login"
              className="text-brand-ink inline-flex min-h-11 items-center underline underline-offset-4"
            >
              Back to sign in
            </Link>
          </p>
        </CardContent>
      </Card>
    </FrontDoorFrame>
  );
}
