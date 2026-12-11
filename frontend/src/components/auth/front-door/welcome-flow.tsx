"use client";

import { useCallback, useEffect, useReducer, useRef, useState } from "react";

import { DocumentLink } from "@/components/document-link";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { bffFetch, BffRequestError } from "@/lib/api/client";
import { slugFor } from "@/lib/auth/workspace-slug";
import {
  nameIsValid,
  NAME_MAX,
  NAME_MIN,
  PHASES,
  phaseIndex,
  reduceWelcome,
  WELCOME_START,
  type Beat,
  type EntityKind,
  type Phase,
  type WelcomeEvent,
  type WelcomeState,
} from "@/lib/domain/welcome-beats";
import { PRICING_CONFIG } from "@/lib/pricing/config";
import { useInputModality } from "@/lib/use-input-modality";
import { useMotionAllowed } from "@/lib/use-motion";
import { cn } from "@/lib/utils";

import { FrontDoorFrame } from "./front-door-frame";
import { KindMark, WelcomeStage } from "./welcome-stage";

/** The words for each phase, in the card's live list. */
const PHASE_WORDS: Record<Phase, string> = {
  registered: "Workspace registered",
  provisioning: "Setting up storage",
  config_ready: "Configuration ready",
  dataset_ready: "Default dataset ready",
  keys_ready: "Access keys sealed",
  active: "Ready",
};

const POLL_MS = 1_000;
/** After this long the card says so and polls less often — but never declares
 * a failure itself: only the server's `failed` offers "Try again", because the
 * retry route refuses a workspace that is still provisioning. */
const SLOW_MS = 120_000;
const SLOW_POLL_MS = 5_000;

const KINDS: readonly { value: EntityKind; title: string; line: string }[] = [
  { value: "person", title: "People", line: "Contacts, leads, customers" },
  { value: "account", title: "Accounts", line: "Companies and organisations" },
];

interface Status {
  org: string;
  phase: Phase;
  failed: boolean;
}

/**
 * /welcome (#1403): a founder builds a workspace in five beats — who they
 * are, its name, what it resolves, provisioning, ready. The beats are
 * `welcome-beats.ts`'s reducer; this draws them and feeds it the two kinds of
 * event it accepts: the person's input, and the status endpoint's phases.
 *
 * Motion is decided at dispatch: a beat taken with a pointer slides in, one
 * taken with Enter or Space just changes (motion.md: a keyboard-initiated
 * action is a disqualifier), and reduced motion stills both. Focus moves to
 * each new beat's heading, so the whole flow runs on the keyboard.
 */
export function WelcomeFlow({
  email,
  name: personName,
  initial = WELCOME_START,
}: {
  email: string;
  name: string | null;
  initial?: WelcomeState;
}) {
  const [state, dispatchState] = useReducer(reduceWelcome, initial);
  const [moved, setMoved] = useState<{ beat: Beat; count: number } | null>(null);
  const [slug, setSlug] = useState<string | undefined>(undefined);
  const [suggestion, setSuggestion] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const [hydrated, setHydrated] = useState(false);
  const [takingLong, setTakingLong] = useState(false);
  // Advances after every poll's answer, kept or dropped: the poll re-arms on
  // it, so a phase that stays the same for many polls is still asked about.
  const [pollTick, setPollTick] = useState(0);
  const modality = useInputModality();
  const motionAllowed = useMotionAllowed();
  const heading = useRef<HTMLHeadingElement>(null);
  const started = useRef(0);
  const lastBeat = useRef<Beat>(state.beat);

  useEffect(() => {
    started.current = Date.now();
    setHydrated(true);
  }, []);

  /**
   * Dispatch, deciding here — at the press — whether a beat change may move:
   * a pointer's may, a key's may not, and a phase the server reported may,
   * because it was seen to happen rather than caused by a key.
   */
  function dispatch(event: WelcomeEvent) {
    const next = reduceWelcome(state, event);
    if (next.beat !== state.beat) {
      const animate = motionAllowed && (event.type === "status" || modality.current === "pointer");
      setMoved((previous) =>
        animate ? { beat: next.beat, count: (previous?.count ?? 0) + 1 } : null,
      );
    }
    dispatchState(event);
  }

  // The status poll's dispatch must be stable, or every render re-arms the
  // poll; it reads whether motion is allowed through a ref kept current here.
  const motionRef = useRef(motionAllowed);
  useEffect(() => {
    motionRef.current = motionAllowed;
  }, [motionAllowed]);
  const dispatchStatus = useCallback((event: Extract<WelcomeEvent, { type: "status" }>) => {
    // Only "active" moves a beat (provisioning → ready), and the server
    // reported it while the founder watched, so it may move.
    if (event.phase === "active" && !event.failed && motionRef.current) {
      setMoved((previous) => ({ beat: "ready", count: (previous?.count ?? 0) + 1 }));
    }
    dispatchState(event);
  }, []);

  // A new beat: focus its heading, so the next control is one Tab away.
  useEffect(() => {
    if (lastBeat.current === state.beat) return;
    lastBeat.current = state.beat;
    heading.current?.focus({ preventScroll: true });
  }, [state.beat]);

  // Poll the real phases while provisioning; a dropped poll is not a failure.
  useEffect(() => {
    if (state.beat !== "provisioning" || !state.org || state.failed) return;
    const org = state.org;
    const slow = Date.now() - started.current > SLOW_MS;
    setTakingLong(slow);
    let cancelled = false;
    const timer = window.setTimeout(
      () => {
        bffFetch(`/api/auth/signup/status?org=${encodeURIComponent(org)}`)
          .then((status) => {
            if (cancelled) return;
            dispatchStatus({
              type: "status",
              org: status.org,
              phase: status.phase,
              failed: status.failed,
            });
            setPollTick((tick) => tick + 1);
          })
          .catch(() => {
            // A dropped poll is not a failed workspace: ask again next tick.
            if (!cancelled) setPollTick((tick) => tick + 1);
          });
      },
      slow ? SLOW_POLL_MS : POLL_MS,
    );
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
    // `pollTick` re-arms the poll after every answer; it is not read inside,
    // which is the point. (Re-arming on `phase` alone stalled on a slow phase:
    // the same answer twice changed nothing, and polling stopped.)
  }, [state.beat, state.org, state.failed, pollTick, dispatchStatus]);

  async function create(withSlug: string | undefined) {
    setPending(true);
    setError(null);
    setSuggestion(null);
    try {
      const result = await bffFetch("/api/auth/signup/workspace", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          display_name: state.name,
          entity_type: state.kind,
          terms_accepted: state.terms,
          ...(withSlug ? { slug: withSlug } : {}),
        }),
      });
      const url = new URL(window.location.href);
      url.searchParams.set("org", result.org);
      window.history.replaceState(window.history.state, "", url);
      started.current = Date.now();
      dispatch({ type: "created", org: result.org, failed: result.state === "failed" });
    } catch (cause) {
      if (cause instanceof BffRequestError) {
        const detail = cause.error.detail as { redirect?: string; suggestion?: string } | undefined;
        if (detail?.redirect) {
          window.location.assign(detail.redirect);
          return;
        }
        setSuggestion(detail?.suggestion ?? null);
        setError(cause.message);
      } else {
        setError("that did not work — try again");
      }
    } finally {
      setPending(false);
    }
  }

  async function retry() {
    if (!state.org) return;
    setError(null);
    started.current = Date.now();
    try {
      const result = await bffFetch("/api/auth/signup/retry", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ org: state.org }),
      });
      dispatch({ type: "retry", org: result.org, failed: result.state === "failed" });
    } catch (cause) {
      setError(cause instanceof BffRequestError ? cause.message : "that did not work — try again");
    }
  }

  const shownSlug = slug ?? slugFor(state.name);
  const beatClass = cn(
    "grid gap-4",
    moved?.beat === state.beat && moved.count > 0 && "welcome-beat-moved",
  );
  const headingProps = {
    ref: heading,
    tabIndex: -1,
    className: "text-xl font-semibold tracking-tight outline-none",
    "data-testid": "welcome-heading",
  } as const;

  return (
    <FrontDoorFrame
      door="welcome"
      phoneStage={state.beat === "provisioning" || state.beat === "ready" ? "band" : "hidden"}
      stage={
        <WelcomeStage
          beat={state.beat}
          name={state.name}
          slug={shownSlug}
          kind={state.kind}
          phase={state.phase}
        />
      }
    >
      <Card className="w-full max-w-sm" data-testid="welcome-card" data-beat={state.beat}>
        <CardContent className="pt-6">
          <div key={`${state.beat}-${String(moved?.count ?? 0)}`} className={beatClass}>
            {state.beat === "identity" && (
              <>
                <CardHeader className="space-y-2 p-0">
                  <h1 {...headingProps}>Welcome to DupeZero</h1>
                  <CardDescription data-testid="welcome-email">
                    Free for up to {PRICING_CONFIG.FREE_PLAN_RECORDS} records. Signed in as {email}.
                  </CardDescription>
                </CardHeader>
                <div
                  className="flex items-center gap-3 rounded-md border p-3"
                  data-testid="welcome-identity"
                >
                  <span
                    aria-hidden="true"
                    className="bg-foreground text-background flex size-10 shrink-0 items-center justify-center rounded-full text-sm font-medium"
                  >
                    {(personName ?? email).slice(0, 1).toUpperCase()}
                  </span>
                  <span className="grid min-w-0">
                    <span className="truncate text-sm font-medium">{personName ?? email}</span>
                    <span className="text-muted-foreground truncate text-xs">Google · {email}</span>
                  </span>
                </div>
                <Button
                  disabled={!hydrated}
                  onClick={() => {
                    dispatch({ type: "continue" });
                  }}
                  data-testid="welcome-continue"
                >
                  Continue
                </Button>
              </>
            )}

            {state.beat === "name" && (
              <form
                className="grid gap-4"
                onSubmit={(event) => {
                  event.preventDefault();
                  if (!nameIsValid(state.name)) {
                    setError(`Use ${String(NAME_MIN)} to ${String(NAME_MAX)} characters.`);
                    return;
                  }
                  setError(null);
                  dispatch({ type: "submit-name" });
                }}
              >
                <h1 {...headingProps}>Name your workspace</h1>
                <div className="grid gap-1.5">
                  <Label htmlFor="workspace-name">Workspace name</Label>
                  <Input
                    id="workspace-name"
                    required
                    minLength={NAME_MIN}
                    maxLength={NAME_MAX}
                    autoComplete="organization"
                    value={state.name}
                    aria-describedby="workspace-slug"
                    onChange={(event) => {
                      dispatch({ type: "name", name: event.target.value });
                      setSlug(undefined);
                    }}
                    data-testid="welcome-name"
                  />
                  <p
                    id="workspace-slug"
                    className="text-muted-foreground min-h-4 font-mono text-xs"
                    data-testid="welcome-slug"
                  >
                    {shownSlug ? `dupezero.com/${shownSlug}` : " "}
                  </p>
                </div>
                {error && (
                  <p className="text-negative text-sm" role="alert" data-testid="welcome-error">
                    {error}
                  </p>
                )}
                <div className="grid grid-cols-2 gap-2">
                  <Button
                    type="button"
                    variant="outline"
                    onClick={() => {
                      setError(null);
                      dispatch({ type: "back" });
                    }}
                    data-testid="welcome-back"
                  >
                    Back
                  </Button>
                  <Button type="submit" disabled={!hydrated} data-testid="welcome-name-next">
                    Continue
                  </Button>
                </div>
              </form>
            )}

            {state.beat === "kind" && (
              <form
                className="grid gap-4"
                onSubmit={(event) => {
                  event.preventDefault();
                  void create(slug);
                }}
              >
                <fieldset className="grid gap-3">
                  <legend className="mb-3">
                    <h1 {...headingProps}>What do you deduplicate?</h1>
                  </legend>
                  <div className="welcome-kinds">
                    {KINDS.map((kind) => (
                      <label key={kind.value} className="welcome-kind">
                        <input
                          type="radio"
                          name="entity-type"
                          value={kind.value}
                          checked={state.kind === kind.value}
                          onChange={() => {
                            dispatch({ type: "kind", kind: kind.value });
                          }}
                          data-testid={`welcome-type-${kind.value}`}
                        />
                        <span className="welcome-kind-text">
                          <span className="text-sm">
                            <span className="font-medium">{kind.title}</span>
                            <span className="text-muted-foreground"> — {kind.line}</span>
                          </span>
                          <span aria-hidden="true">
                            <KindMark kind={kind.value} />
                          </span>
                        </span>
                      </label>
                    ))}
                  </div>
                </fieldset>
                <label className="flex min-h-11 items-center gap-3 text-sm">
                  <input
                    type="checkbox"
                    className="accent-brand-ink size-4"
                    checked={state.terms}
                    onChange={(event) => {
                      dispatch({ type: "terms", accepted: event.target.checked });
                    }}
                    data-testid="welcome-terms"
                  />
                  <span>
                    I accept the{" "}
                    <DocumentLink
                      href="/legal/terms"
                      className="text-brand-ink underline underline-offset-4"
                    >
                      terms
                    </DocumentLink>
                  </span>
                </label>
                {error && (
                  <p className="text-negative text-sm" role="alert" data-testid="welcome-error">
                    {error}
                  </p>
                )}
                {suggestion && (
                  <Button
                    type="button"
                    variant="outline"
                    onClick={() => {
                      setSlug(suggestion);
                      void create(suggestion);
                    }}
                    data-testid="welcome-suggestion"
                  >
                    Use dupezero.com/{suggestion}
                  </Button>
                )}
                <div className="grid grid-cols-2 gap-2">
                  <Button
                    type="button"
                    variant="outline"
                    onClick={() => {
                      setError(null);
                      setSuggestion(null);
                      dispatch({ type: "back" });
                    }}
                    data-testid="welcome-back"
                  >
                    Back
                  </Button>
                  <Button
                    type="submit"
                    disabled={!hydrated || pending || !state.terms}
                    data-testid="welcome-submit"
                  >
                    {pending ? "Creating…" : "Create workspace"}
                  </Button>
                </div>
              </form>
            )}

            {state.beat === "provisioning" && (
              <div className="grid gap-4">
                <h1 {...headingProps}>Setting up {state.name.trim()}</h1>
                <ol className="grid gap-2 text-sm" data-testid="welcome-progress">
                  {PHASES.map((phase, index) => {
                    const done = index <= phaseIndex(state.phase);
                    return (
                      <li
                        key={phase}
                        className={done ? "" : "text-muted-foreground"}
                        data-testid={`welcome-phase-${phase}`}
                        data-done={done}
                      >
                        {done ? "✓ " : "· "}
                        {PHASE_WORDS[phase]}
                      </li>
                    );
                  })}
                </ol>
                <p className="sr-only" role="status">
                  {state.phase ? PHASE_WORDS[state.phase] : "Starting"}
                </p>
                {takingLong && !state.failed && (
                  <p className="text-muted-foreground text-sm" data-testid="welcome-slow">
                    This is taking longer than usual — we&apos;ll keep checking.
                  </p>
                )}
                {state.failed && (
                  <div className="grid gap-2">
                    <p className="text-negative text-sm" role="alert" data-testid="welcome-failed">
                      We couldn&apos;t finish setting up your workspace — try again.
                    </p>
                    <Button onClick={() => void retry()} data-testid="welcome-retry">
                      Try again
                    </Button>
                  </div>
                )}
                {error && (
                  <p className="text-negative text-sm" role="alert">
                    {error}
                  </p>
                )}
              </div>
            )}

            {state.beat === "ready" && state.org && (
              <div className="grid gap-4" data-testid="welcome-ready">
                <h1 {...headingProps}>Your workspace is ready</h1>
                <p className="text-muted-foreground text-sm">
                  {state.name.trim()} is set up on the free plan, for up to{" "}
                  {PRICING_CONFIG.FREE_PLAN_RECORDS} records.
                </p>
                <Button asChild data-testid="welcome-open">
                  <a href={`/${state.org}`}>Open {state.name.trim()}</a>
                </Button>
              </div>
            )}
          </div>
        </CardContent>
      </Card>
    </FrontDoorFrame>
  );
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_7c9c945323a8cbd9: [`/api/auth/signup/status`, Status];
    r_f33a05bf9b853f40: [
      `post /api/auth/signup/workspace`,
      { org: string; state: "provisioning" | "failed" },
    ];
    r_3ffe7366304fe559: [`post /api/auth/signup/retry`, { org: string; state: string }];
  }
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    signup_workspace: [
      "post /api/auth/signup/workspace",
      { org: string; state: "provisioning" | "failed" },
    ];
  }
}
