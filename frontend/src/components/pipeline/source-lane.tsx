"use client";

import { useState } from "react";
import { Clock, Trash2, Upload } from "lucide-react";

import { CronBuilder } from "@/components/schedules/cron-builder";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { StatusChip } from "@/components/ui/status-chip";
import { BffRequestError } from "@/lib/api/client";
import {
  CONTINUOUS,
  bindingCaveat,
  describeCadence,
  describeLanded,
  describeRead,
  DEFAULT_KEY_PATTERN,
  keyPatternFor,
  lakeInstant,
  sourceBody,
  type Offer,
  type PipelineLive,
  type SourceLane,
} from "@/lib/domain/bindings";
import {
  connectionLabel,
  connectionTarget,
  providerLabel,
  type Connection,
} from "@/lib/domain/connections";
import { relativeTime } from "@/lib/format";
import type { LandedReceipt } from "@/lib/query/bindings";
import { useCreateBinding, useDeleteBinding, useUpdateBinding } from "@/lib/query/bindings";
import { useObservedChange } from "@/lib/use-motion";

const SELECT =
  "border-input bg-background h-11 w-full min-w-0 rounded-md border px-3 text-sm lg:h-9";

/** Standard objects offered as suggestions; any API name, custom ones too, is accepted. */
const SALESFORCE_OBJECTS = ["Account", "Contact", "Lead"] as const;

/** Which of a lane's inline forms is open, if any. One at a time across the page. */
export type LaneForm = "add" | "cadence" | "remove";

function errorText(cause: unknown): string {
  return cause instanceof BffRequestError ? cause.message : "that did not work";
}

/**
 * Attach a pull to a source nothing pulls into yet: which connection, what
 * it reads, how often. The source is the lane's, fixed.
 */
function AddPull({
  org,
  ds,
  source,
  offers,
  onDone,
}: {
  org: string;
  ds: string;
  source: string;
  offers: readonly Offer[];
  onDone: () => void;
}) {
  const create = useCreateBinding(org, ds);
  const firstOffered = offers.find((offer) => offer.offered)?.connection ?? null;
  // Until the reader picks one, the first connection that can be chosen is.
  const [picked, setPicked] = useState("");
  const connectionId = picked || (firstOffered?.id ?? "");
  const [object, setObject] = useState("");
  const [mode, setMode] = useState<"incremental" | "full">("incremental");
  const [folder, setFolder] = useState("");
  const [continuous, setContinuous] = useState(true);
  const [cron, setCron] = useState("0 6 * * *");
  const [error, setError] = useState<string | null>(null);
  const connection: Connection | null =
    offers.find((offer) => offer.offered && offer.connection.id === connectionId)?.connection ??
    null;
  const isS3 = connection?.provider === "s3";
  const id = (name: string) => `pull-${source}-${name}`;

  if (offers.length === 0) {
    return (
      <p className="text-muted-foreground text-sm" data-testid="pipeline-no-source-connection">
        No connection that carries data in yet — add one under Connections, then attach it here.
      </p>
    );
  }

  return (
    <form
      className="flex flex-col gap-3 border-t pt-3"
      data-testid={`pipeline-add-pull-${source}`}
      onSubmit={(event) => {
        event.preventDefault();
        setError(null);
        const built = sourceBody({
          connection,
          source,
          cadence: isS3 && continuous ? CONTINUOUS : cron,
          object,
          mode,
          where: "",
          folder,
        });
        if (!built.ok) {
          setError(built.error);
          return;
        }
        create
          .mutateAsync(built.body)
          .then(onDone)
          .catch((cause: unknown) => {
            setError(errorText(cause));
          });
      }}
    >
      <div className="grid min-w-0 content-start gap-1.5">
        <Label htmlFor={id("connection")}>Pull from</Label>
        <select
          id={id("connection")}
          className={SELECT}
          value={connectionId}
          data-testid="pull-connection"
          onChange={(event) => {
            setPicked(event.target.value);
            setError(null);
          }}
        >
          {offers.map(({ connection: option, offered, reason }) => (
            <option key={option.id} value={option.id} disabled={!offered}>
              {connectionLabel(option)} · {providerLabel(option.provider)}
              {offered ? "" : ` — ${reason ?? "not available"}`}
            </option>
          ))}
        </select>
      </div>

      {connection?.provider === "salesforce" && (
        <div className="grid gap-3 sm:grid-cols-2">
          <div className="grid min-w-0 content-start gap-1.5">
            <Label htmlFor={id("object")}>Salesforce object</Label>
            <Input
              id={id("object")}
              value={object}
              list={id("objects")}
              placeholder="Account"
              autoComplete="off"
              spellCheck={false}
              data-testid="pull-object"
              onChange={(event) => {
                setObject(event.target.value);
              }}
            />
            <datalist id={id("objects")}>
              {SALESFORCE_OBJECTS.map((name) => (
                <option key={name} value={name} />
              ))}
            </datalist>
          </div>
          <div className="grid min-w-0 content-start gap-1.5">
            <Label htmlFor={id("mode")}>Each pull fetches</Label>
            <select
              id={id("mode")}
              className={SELECT}
              value={mode}
              data-testid="pull-mode"
              onChange={(event) => {
                setMode(event.target.value === "full" ? "full" : "incremental");
              }}
            >
              <option value="incremental">Records changed since the last pull</option>
              <option value="full">Every record</option>
            </select>
          </div>
        </div>
      )}

      {isS3 && (
        <div className="grid min-w-0 content-start gap-1.5">
          <Label htmlFor={id("folder")}>Folder (optional)</Label>
          <Input
            id={id("folder")}
            value={folder}
            placeholder="inbound"
            autoComplete="off"
            spellCheck={false}
            data-testid="pull-folder"
            onChange={(event) => {
              setFolder(event.target.value);
            }}
          />
          <p className="text-muted-foreground text-xs break-all" data-testid="pull-reads">
            Reads the CSV files in{" "}
            <span className="font-mono">
              {connectionTarget(connection) ?? ""}
              {(keyPatternFor(folder) ?? DEFAULT_KEY_PATTERN).replace("{source}", source)}
            </span>
          </p>
          <ContinuousChoice continuous={continuous} onChange={setContinuous} />
        </div>
      )}

      {!(isS3 && continuous) && <CronBuilder value={cron} onChange={setCron} />}

      <div className="flex flex-wrap items-center gap-2">
        <Button type="submit" disabled={create.isPending || !connection} data-testid="pull-create">
          {create.isPending ? "Saving…" : "Start pulling"}
        </Button>
        <Button type="button" variant="ghost" onClick={onDone}>
          Cancel
        </Button>
        {error && (
          <p className="text-negative text-sm" role="alert">
            {error}
          </p>
        )}
      </div>
    </form>
  );
}

/** Object storage's own cadence: read each file as it arrives, checked every minute. */
function ContinuousChoice({
  continuous,
  onChange,
}: {
  continuous: boolean;
  onChange: (continuous: boolean) => void;
}) {
  return (
    <label className="flex min-h-11 items-center gap-2 text-sm lg:min-h-0">
      <input
        type="checkbox"
        className="accent-brand size-4"
        checked={continuous}
        data-testid="pull-continuous"
        onChange={(event) => {
          onChange(event.target.checked);
        }}
      />
      Read files as they arrive, checked every minute
    </label>
  );
}

/**
 * Change a pull's cadence. A Salesforce pull's schedule is retargeted on
 * er-server; an S3 pull may also go back to reading files as they arrive.
 */
function ChangeCadence({
  org,
  ds,
  bindingId,
  provider,
  current,
  onDone,
}: {
  org: string;
  ds: string;
  bindingId: string;
  provider: string;
  current: string | null | undefined;
  onDone: () => void;
}) {
  const update = useUpdateBinding(org, ds);
  const [cron, setCron] = useState("0 6 * * *");
  const [continuous, setContinuous] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const isS3 = provider === "s3";
  return (
    <form
      className="flex flex-col gap-3 border-t pt-3"
      data-testid="pipeline-change-cadence"
      onSubmit={(event) => {
        event.preventDefault();
        setError(null);
        update
          .mutateAsync({ bindingId, patch: { cadence: isS3 && continuous ? CONTINUOUS : cron } })
          .then(onDone)
          .catch((cause: unknown) => {
            setError(errorText(cause));
          });
      }}
    >
      <p className="text-muted-foreground text-sm">Now: {describeCadence(current)}</p>
      {isS3 && <ContinuousChoice continuous={continuous} onChange={setContinuous} />}
      {!(isS3 && continuous) && <CronBuilder value={cron} onChange={setCron} />}
      <div className="flex flex-wrap items-center gap-2">
        <Button type="submit" disabled={update.isPending} data-testid="cadence-save">
          {update.isPending ? "Saving…" : "Save cadence"}
        </Button>
        <Button type="button" variant="ghost" onClick={onDone}>
          Cancel
        </Button>
        {error && (
          <p className="text-negative text-sm" role="alert">
            {error}
          </p>
        )}
      </div>
    </form>
  );
}

/**
 * One published source: where its records come from and when, and the last
 * delivery that landed in it. A source no connection pulls into is fed by
 * upload or by API push, and says so.
 *
 * Still on first render. Two things move, each only when a later read shows
 * it changed while the reader was here: the last-landed line rises in when a
 * new delivery lands, and the lane's "from" block rises in when a pull is
 * attached or removed.
 */
export function SourceLaneView({
  org,
  ds,
  lane,
  connection,
  receipt,
  offers,
  live,
  isAdmin,
  now,
  open,
  onOpen,
}: {
  org: string;
  ds: string;
  lane: SourceLane;
  /** The binding's connection, when it is in the org's list. */
  connection: Connection | null;
  /** The newest receipt: `undefined` while loading, `null` when nothing has landed. */
  receipt: LandedReceipt | null | undefined;
  offers: readonly Offer[];
  live: PipelineLive;
  isAdmin: boolean;
  now: Date;
  open: LaneForm | null;
  onOpen: (form: LaneForm | null) => void;
}) {
  const remove = useDeleteBinding(org, ds);
  const [error, setError] = useState<string | null>(null);
  const binding = lane.binding;
  const attached = useObservedChange(binding?.id ?? null);
  const landed = useObservedChange(receipt === undefined ? undefined : (receipt?.id ?? null));
  const caveat = binding ? bindingCaveat(binding, live) : null;
  const read = binding ? describeRead(binding) : null;

  return (
    <li
      className="flex flex-col gap-2 p-4"
      data-testid={`pipeline-source-${lane.source}`}
      data-bound={binding ? "true" : "false"}
    >
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        <span className="font-mono text-sm font-medium">{lane.source}</span>
        {lane.priority_rank !== null && (
          <span
            className="text-muted-foreground text-xs"
            title="Its rank when golden-record rules prefer the source you trust most"
          >
            trust rank {lane.priority_rank}
          </span>
        )}
      </div>

      <div
        key={attached}
        className={attached > 0 ? "animate-rise-in flex flex-col gap-1" : "flex flex-col gap-1"}
        data-testid="pipeline-source-from"
      >
        {binding ? (
          <>
            <p className="text-sm">
              From{" "}
              <span className="font-medium">
                {connection ? connectionLabel(connection) : "a connection no longer listed"}
              </span>
              <span className="text-muted-foreground"> · {providerLabel(binding.provider)}</span>
            </p>
            {read && (
              <p className="text-muted-foreground text-xs break-all">
                {binding.provider === "s3" && connection ? (
                  // Where the poller lists: the connection's prefix, then the pattern.
                  <span className="font-mono">
                    {connectionTarget(connection)}
                    {read}
                  </span>
                ) : (
                  read
                )}
              </p>
            )}
            <p className="flex items-center gap-1.5 text-xs" title={binding.cadence ?? undefined}>
              <Clock className="text-muted-foreground size-3.5 shrink-0" aria-hidden />
              <span data-testid="pipeline-source-cadence">{describeCadence(binding.cadence)}</span>
            </p>
            {caveat && (
              <span className="flex flex-wrap items-center gap-2 text-xs">
                <StatusChip tone={caveat.tone}>{caveat.label}</StatusChip>
                <span className="text-muted-foreground">{caveat.detail}</span>
              </span>
            )}
          </>
        ) : (
          <p className="text-muted-foreground flex items-center gap-1.5 text-sm">
            <Upload className="size-3.5 shrink-0" aria-hidden />
            By upload or API push — nothing pulls into it on a schedule
          </p>
        )}
      </div>

      <p
        key={`landed-${String(landed)}`}
        className={landed > 0 ? "animate-rise-in text-xs" : "text-xs"}
        data-testid="pipeline-source-landed"
        data-watched={landed > 0 ? "true" : "false"}
      >
        {receipt === undefined ? (
          // Reserved from the first render, so a landing line never resizes the lane.
          " "
        ) : receipt === null ? (
          <span className="text-muted-foreground">Nothing has landed yet</span>
        ) : (
          <>
            <span className="text-muted-foreground">Last landed </span>
            <time dateTime={lakeInstant(receipt.created_at)} title={receipt.created_at}>
              {relativeTime(lakeInstant(receipt.created_at), now)}
            </time>
            <span className="text-muted-foreground"> · </span>
            <span className="tabular-nums">{describeLanded(receipt)}</span>
          </>
        )}
      </p>

      {isAdmin && open === null && (
        <div className="flex flex-wrap gap-2">
          {binding ? (
            <>
              {(binding.provider === "salesforce" || binding.provider === "s3") && (
                <Button
                  variant="outline"
                  data-testid="pipeline-source-change-cadence"
                  onClick={() => {
                    setError(null);
                    onOpen("cadence");
                  }}
                >
                  Change cadence
                </Button>
              )}
              <Button
                variant="ghost"
                data-testid="pipeline-source-remove"
                aria-label={`Stop pulling into ${lane.source}`}
                onClick={() => {
                  setError(null);
                  onOpen("remove");
                }}
              >
                <Trash2 /> Stop pulling
              </Button>
            </>
          ) : (
            <Button
              variant="outline"
              data-testid="pipeline-source-add"
              onClick={() => {
                setError(null);
                onOpen("add");
              }}
            >
              Pull on a schedule
            </Button>
          )}
        </div>
      )}

      {open === "add" && !binding && (
        <AddPull
          org={org}
          ds={ds}
          source={lane.source}
          offers={offers}
          onDone={() => {
            onOpen(null);
          }}
        />
      )}
      {open === "cadence" && binding && (
        <ChangeCadence
          org={org}
          ds={ds}
          bindingId={binding.id}
          provider={binding.provider}
          current={binding.cadence}
          onDone={() => {
            onOpen(null);
          }}
        />
      )}
      {open === "remove" && binding && (
        <div className="flex flex-col gap-2 border-t pt-3" data-testid="pipeline-source-confirm">
          <p className="text-sm">
            Stop pulling into <span className="font-mono">{lane.source}</span>? Records already
            landed stay; uploads and API pushes still feed it.
          </p>
          <div className="flex flex-wrap gap-2">
            <Button
              variant="destructive"
              data-testid="pipeline-source-remove-confirm"
              disabled={remove.isPending}
              onClick={() => {
                remove
                  .mutateAsync(binding.id)
                  .then(() => {
                    onOpen(null);
                  })
                  .catch((cause: unknown) => {
                    setError(errorText(cause));
                  });
              }}
            >
              Stop pulling
            </Button>
            <Button
              variant="ghost"
              onClick={() => {
                onOpen(null);
              }}
            >
              Keep it
            </Button>
          </div>
        </div>
      )}
      {error && (
        <p className="text-negative text-sm" role="alert">
          {error}
        </p>
      )}
    </li>
  );
}
