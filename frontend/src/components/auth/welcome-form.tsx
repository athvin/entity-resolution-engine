"use client";

import { useEffect, useRef, useState } from "react";
import Link from "next/link";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { bffFetch, BffRequestError } from "@/lib/api/client";
import { slugFor } from "@/lib/auth/workspace-slug";

/** The phases the status route reports, in order, with the words for each. */
const PHASES = [
  ["registered", "Workspace registered"],
  ["provisioning", "Setting up storage"],
  ["config_ready", "Configuration ready"],
  ["dataset_ready", "Default dataset ready"],
  ["keys_ready", "Access keys sealed"],
  ["active", "Ready"],
] as const;
type Phase = (typeof PHASES)[number][0];

interface Status {
  org: string;
  phase: Phase;
  failed: boolean;
}

const POLL_MS = 1_000;
/** After this long the form says so and polls less often — but never declares
 * a failure itself: only the server's `failed` offers "Try again", because
 * the retry route refuses a workspace that is still provisioning. */
const SLOW_MS = 120_000;
const SLOW_POLL_MS = 5_000;

/**
 * /welcome's form (#1402): name the workspace, choose what it resolves, accept
 * the terms — then watch the REAL provisioning phases come in. Functional on
 * purpose; the scene is #1403's, tuned to the measured provisioning time.
 *
 * Progress moves only when the server reports a phase (never filled in between
 * polls), and a failure says so and offers "Try again", which re-runs the same
 * steps for the same workspace.
 */
export function WelcomeForm({ email }: { email: string }) {
  const [name, setName] = useState("");
  const [entityType, setEntityType] = useState<"person" | "account">("person");
  const [terms, setTerms] = useState(false);
  const [slug, setSlug] = useState<string | undefined>(undefined);
  const [suggestion, setSuggestion] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState<Status | null>(null);
  const [hydrated, setHydrated] = useState(false);
  const [takingLong, setTakingLong] = useState(false);
  const started = useRef(0);

  useEffect(() => {
    setHydrated(true);
  }, []);

  useEffect(() => {
    if (!status || status.failed || status.phase === "active") {
      if (status?.phase === "active") window.location.assign(`/${status.org}`);
      return;
    }
    const slow = Date.now() - started.current > SLOW_MS;
    setTakingLong(slow);
    const timer = window.setTimeout(
      () => {
        bffFetch<Status>(`/api/auth/signup/status?org=${encodeURIComponent(status.org)}`)
          .then(setStatus)
          .catch(() => {
            // A dropped poll is not a failed workspace: ask again next tick.
            setStatus({ ...status });
          });
      },
      slow ? SLOW_POLL_MS : POLL_MS,
    );
    return () => {
      window.clearTimeout(timer);
    };
  }, [status]);

  async function create(withSlug: string | undefined) {
    setPending(true);
    setError(null);
    setSuggestion(null);
    try {
      const result = await bffFetch<{ org: string; state: "provisioning" | "failed" }>(
        "/api/auth/signup/workspace",
        {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({
            display_name: name,
            entity_type: entityType,
            terms_accepted: terms,
            ...(withSlug ? { slug: withSlug } : {}),
          }),
        },
      );
      started.current = Date.now();
      setStatus({ org: result.org, phase: "registered", failed: result.state === "failed" });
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
    if (!status) return;
    setError(null);
    started.current = Date.now();
    try {
      const result = await bffFetch<{ org: string; state: string }>("/api/auth/signup/retry", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ org: status.org }),
      });
      setStatus({ org: result.org, phase: "registered", failed: result.state === "failed" });
    } catch (cause) {
      setError(cause instanceof BffRequestError ? cause.message : "that did not work — try again");
    }
  }

  if (status) {
    const reached = PHASES.findIndex(([phase]) => phase === status.phase);
    return (
      <div className="grid gap-4" data-testid="welcome-progress">
        <ol className="grid gap-2 text-sm">
          {PHASES.map(([phase, label], index) => (
            <li
              key={phase}
              className={index <= reached ? "" : "text-muted-foreground"}
              data-testid={`welcome-phase-${phase}`}
              data-done={index <= reached}
            >
              {index <= reached ? "✓ " : "· "}
              {label}
            </li>
          ))}
        </ol>
        {takingLong && !status.failed && (
          <p className="text-muted-foreground text-sm" role="status" data-testid="welcome-slow">
            This is taking longer than usual — we&apos;ll keep checking.
          </p>
        )}
        {status.failed && (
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
    );
  }

  const preview = slug ?? slugFor(name);
  return (
    <form
      method="post"
      className="grid gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        void create(slug);
      }}
    >
      <p className="text-muted-foreground text-sm">Signed in with Google as {email}.</p>
      <div className="grid gap-1.5">
        <Label htmlFor="workspace-name">Workspace name</Label>
        <Input
          id="workspace-name"
          required
          minLength={2}
          maxLength={60}
          value={name}
          onChange={(event) => {
            setName(event.target.value);
            setSlug(undefined);
          }}
          data-testid="welcome-name"
        />
        {preview && (
          <p className="text-muted-foreground text-xs" data-testid="welcome-slug">
            dupezero.com/{preview}
          </p>
        )}
      </div>
      <fieldset className="grid gap-2">
        <legend className="text-sm font-medium">What will you resolve?</legend>
        {(
          [
            ["person", "People — contacts, leads, customers"],
            ["account", "Accounts — companies and organisations"],
          ] as const
        ).map(([value, label]) => (
          <label key={value} className="flex min-h-11 items-center gap-3 text-sm">
            <input
              type="radio"
              name="entity-type"
              value={value}
              checked={entityType === value}
              onChange={() => {
                setEntityType(value);
              }}
              data-testid={`welcome-type-${value}`}
            />
            {label}
          </label>
        ))}
      </fieldset>
      <label className="flex min-h-11 items-center gap-3 text-sm">
        <input
          type="checkbox"
          checked={terms}
          onChange={(event) => {
            setTerms(event.target.checked);
          }}
          data-testid="welcome-terms"
        />
        <span>
          I accept the{" "}
          <Link href="/legal/terms" className="text-brand-ink underline underline-offset-4">
            terms
          </Link>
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
      <Button
        type="submit"
        disabled={!hydrated || pending || !terms || name.trim().length < 2}
        data-testid="welcome-submit"
      >
        {pending ? "Creating…" : "Create workspace"}
      </Button>
    </form>
  );
}
