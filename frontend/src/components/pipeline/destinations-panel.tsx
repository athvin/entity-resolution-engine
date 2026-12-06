"use client";

import { useMemo, useState } from "react";
import Link from "next/link";
import { FileOutput, Plus, Trash2, Webhook } from "lucide-react";

import { CronBuilder } from "@/components/schedules/cron-builder";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { StatusChip } from "@/components/ui/status-chip";
import { BffRequestError } from "@/lib/api/client";
import {
  AFTER_RUN,
  DEFAULT_PATH_TEMPLATE,
  FORMATS,
  RESULT_KINDS,
  bindingCaveat,
  describeKinds,
  describeTrigger,
  destinationBody,
  type Binding,
  type Offer,
  type PipelineLive,
} from "@/lib/domain/bindings";
import {
  connectionLabel,
  connectionTarget,
  hostOf,
  type Connection,
} from "@/lib/domain/connections";
import { useCreateBinding, useDeleteBinding } from "@/lib/query/bindings";
import {
  useCreateWebhook,
  useWebhookEvents,
  type WebhookCreated,
  type WebhookRow,
} from "@/lib/query/webhooks";
import { canSubscribe } from "@/lib/webhooks/format";
import { useArrivals, useLeaving } from "@/lib/use-motion";
import { cn } from "@/lib/utils";

const SELECT =
  "border-input bg-background h-11 w-full min-w-0 rounded-md border px-3 text-sm lg:h-9";

function errorText(cause: unknown): string {
  return cause instanceof BffRequestError ? cause.message : "that did not work";
}

/** Which destination form is open: a webhook, a file destination, or a removal. */
export type DestinationForm = "webhook" | "file" | `remove:${string}`;

/** One destination of either kind, in the order the column lists them. */
type Item =
  | { key: string; binding: Binding; hook?: undefined }
  | { key: string; hook: WebhookRow; binding?: undefined };

/**
 * A signed webhook scoped to this dataset (#1609): its events after every run
 * go to the URL, signed. The secret exists in this one response, so it is
 * shown here, once, the way the Webhooks page shows it.
 */
function AddWebhook({ org, ds, onDone }: { org: string; ds: string; onDone: () => void }) {
  const create = useCreateWebhook(org);
  const catalog = useWebhookEvents(org);
  const [url, setUrl] = useState("");
  const [chosen, setChosen] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [created, setCreated] = useState<WebhookCreated | null>(null);

  if (created) {
    return (
      <div className="flex flex-col gap-2 border-t pt-3" data-testid="pipeline-webhook-created">
        <p className="text-sm">
          Subscribed. Its signing secret is shown once, now — keep it to check each delivery&apos;s{" "}
          <span className="font-mono text-xs">X-ER-Signature</span>.
        </p>
        <code className="bg-muted rounded px-2 py-1 font-mono text-xs break-all">
          {created.secret}
        </code>
        <div>
          <Button variant="outline" onClick={onDone}>
            Done
          </Button>
        </div>
      </div>
    );
  }

  return (
    <form
      className="flex flex-col gap-3 border-t pt-3"
      data-testid="pipeline-add-webhook"
      onSubmit={(event) => {
        event.preventDefault();
        setError(null);
        create
          .mutateAsync({ url: url.trim(), events: chosen, dataset: ds })
          .then(setCreated)
          .catch((cause: unknown) => {
            setError(errorText(cause));
          });
      }}
    >
      <div className="grid min-w-0 content-start gap-1.5">
        <Label htmlFor="pipeline-webhook-url">Endpoint URL</Label>
        <Input
          id="pipeline-webhook-url"
          value={url}
          type="url"
          placeholder="https://example.com/hooks/er"
          data-testid="pipeline-webhook-url"
          onChange={(event) => {
            setUrl(event.target.value);
          }}
        />
      </div>
      <fieldset className="flex flex-col gap-1.5">
        <legend className="mb-1 text-sm font-medium">Events from this dataset</legend>
        {(catalog.data ?? []).map((entry) => (
          <label key={entry.event} className="flex items-start gap-2 text-sm">
            <input
              type="checkbox"
              className="accent-brand mt-1 size-3.5 shrink-0"
              data-testid={`pipeline-webhook-event-${entry.event}`}
              checked={chosen.includes(entry.event)}
              onChange={(change) => {
                const on = change.target.checked;
                setChosen((current) =>
                  on ? [...current, entry.event] : current.filter((e) => e !== entry.event),
                );
              }}
            />
            <span>
              <span className="font-mono text-xs font-medium">{entry.event}</span>
              <span className="text-muted-foreground block text-xs">{entry.description}</span>
            </span>
          </label>
        ))}
      </fieldset>
      <div className="flex flex-wrap items-center gap-2">
        <Button
          type="submit"
          disabled={create.isPending || !canSubscribe(url, chosen)}
          data-testid="pipeline-webhook-create"
        >
          {create.isPending ? "Subscribing…" : "Subscribe"}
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

/** A file destination: which results, in what format, when (#1607 delivers it). */
function AddFile({
  org,
  ds,
  offers,
  onDone,
}: {
  org: string;
  ds: string;
  offers: readonly Offer[];
  onDone: () => void;
}) {
  const create = useCreateBinding(org, ds);
  const offered = offers.filter((offer) => offer.offered);
  const [picked, setPicked] = useState("");
  const connectionId = picked || (offered[0]?.connection.id ?? "");
  const [kinds, setKinds] = useState<string[]>(["golden"]);
  const [format, setFormat] = useState("csv");
  const [afterRun, setAfterRun] = useState(true);
  const [cron, setCron] = useState("0 6 * * *");
  const [template, setTemplate] = useState("");
  const [error, setError] = useState<string | null>(null);
  const connection = offered.find((offer) => offer.connection.id === connectionId)?.connection;

  if (offered.length === 0) {
    return (
      <p className="text-muted-foreground border-t pt-3 text-sm">
        No S3 connection that carries data out yet — add one under Connections.
      </p>
    );
  }
  return (
    <form
      className="flex flex-col gap-3 border-t pt-3"
      data-testid="pipeline-add-file"
      onSubmit={(event) => {
        event.preventDefault();
        setError(null);
        const built = destinationBody({
          connection: connection ?? null,
          result_kinds: kinds,
          format,
          trigger: afterRun ? AFTER_RUN : cron,
          path_template: template,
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
        <Label htmlFor="file-connection">Deliver to</Label>
        <select
          id="file-connection"
          className={SELECT}
          value={connectionId}
          onChange={(event) => {
            setPicked(event.target.value);
          }}
        >
          {offered.map(({ connection: option }) => (
            <option key={option.id} value={option.id}>
              {connectionLabel(option)} · {connectionTarget(option)}
            </option>
          ))}
        </select>
      </div>
      <fieldset className="flex flex-wrap gap-x-4 gap-y-1">
        <legend className="mb-1 text-sm font-medium">Results</legend>
        {RESULT_KINDS.map((kind) => (
          <label key={kind.key} className="flex min-h-11 items-center gap-2 text-sm lg:min-h-0">
            <input
              type="checkbox"
              className="accent-brand size-4"
              checked={kinds.includes(kind.key)}
              onChange={(change) => {
                const on = change.target.checked;
                setKinds((current) =>
                  on ? [...current, kind.key] : current.filter((k) => k !== kind.key),
                );
              }}
            />
            {kind.label}
          </label>
        ))}
      </fieldset>
      <div className="grid gap-3 sm:grid-cols-2">
        <div className="grid min-w-0 content-start gap-1.5">
          <Label htmlFor="file-format">Format</Label>
          <select
            id="file-format"
            className={SELECT}
            value={format}
            onChange={(event) => {
              setFormat(event.target.value);
            }}
          >
            {FORMATS.map((option) => (
              <option key={option} value={option}>
                {option.toUpperCase()}
              </option>
            ))}
          </select>
        </div>
        <div className="grid min-w-0 content-start gap-1.5">
          <Label htmlFor="file-template">Key (optional)</Label>
          <Input
            id="file-template"
            value={template}
            placeholder={DEFAULT_PATH_TEMPLATE}
            spellCheck={false}
            onChange={(event) => {
              setTemplate(event.target.value);
            }}
          />
        </div>
      </div>
      <label className="flex min-h-11 items-center gap-2 text-sm lg:min-h-0">
        <input
          type="checkbox"
          className="accent-brand size-4"
          checked={afterRun}
          onChange={(change) => {
            setAfterRun(change.target.checked);
          }}
        />
        After every run
      </label>
      {!afterRun && <CronBuilder value={cron} onChange={setCron} />}
      <div className="flex flex-wrap items-center gap-2">
        <Button type="submit" disabled={create.isPending}>
          {create.isPending ? "Saving…" : "Add destination"}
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
 * Where this dataset's results go: file destinations (bindings, #1605) and
 * the signed webhooks its events reach (#1609). Reading golden records over
 * the API needs no setup, and the column ends by saying so.
 *
 * A destination added or removed while the reader watches rises in or folds
 * away when the list is read again; a first render is still.
 */
export function DestinationsPanel({
  org,
  ds,
  bindings,
  webhooks,
  connections,
  offers,
  live,
  isAdmin,
  open,
  onOpen,
}: {
  org: string;
  ds: string;
  /** The dataset's bindings as the query holds them; the destinations are picked here. */
  bindings: readonly Binding[] | undefined;
  /** The org's webhooks: those scoped to this dataset and those to every dataset. */
  webhooks: readonly WebhookRow[] | undefined;
  connections: readonly Connection[];
  offers: readonly Offer[];
  live: PipelineLive;
  isAdmin: boolean;
  open: DestinationForm | null;
  onOpen: (form: DestinationForm | null) => void;
}) {
  const remove = useDeleteBinding(org, ds);
  const [error, setError] = useState<string | null>(null);
  // Memoised on the two queries' data, so the list keeps one identity while
  // neither changes: `useLeaving` compares identities, and a list rebuilt on
  // every render would read as a change on every render.
  const items = useMemo((): Item[] | undefined => {
    if (bindings === undefined || webhooks === undefined) return undefined;
    return [
      ...bindings
        .filter((binding) => binding.direction === "egress")
        .map((binding) => ({ key: `binding:${binding.id}`, binding })),
      ...webhooks
        .filter((hook) => !hook.dataset || hook.dataset === ds)
        .map((hook) => ({ key: `hook:${hook.id}`, hook })),
    ];
  }, [bindings, webhooks, ds]);
  const arrivals = useArrivals(items?.map((item) => item.key));
  const { rows, settle } = useLeaving(items, (item) => item.key);

  return (
    <div className="flex flex-col">
      {rows.length === 0 ? (
        <p className="text-muted-foreground p-4 text-sm" data-testid="pipeline-destinations-empty">
          No destinations yet —{" "}
          {isAdmin ? "add a signed webhook below." : "an admin adds them here."}
        </p>
      ) : (
        <ul className="divide-y">
          {rows.map(({ row: item, leaving }) => {
            const motion = cn(
              leaving && "animate-row-leave",
              !leaving && arrivals.has(item.key) && "animate-rise-in",
            );
            const onAnimationEnd = leaving
              ? () => {
                  settle(item.key);
                }
              : undefined;
            if (item.hook) {
              const hook = item.hook;
              return (
                <li
                  key={item.key}
                  className={cn("flex flex-col gap-1 p-4", motion)}
                  onAnimationEnd={onAnimationEnd}
                  data-testid={`pipeline-webhook-${hook.id}`}
                >
                  <p className="flex items-center gap-1.5 text-sm">
                    <Webhook className="text-muted-foreground size-4 shrink-0" aria-hidden />
                    <span className="font-medium">Signed webhook</span>
                    <span className="text-muted-foreground truncate font-mono text-xs">
                      {hostOf(hook.url)}
                    </span>
                  </p>
                  <p className="text-muted-foreground text-xs">
                    {hook.dataset
                      ? "This dataset's events, as they happen"
                      : "Every dataset's events, this one's included"}
                    {" · "}
                    {hook.events.length === 0
                      ? "all events"
                      : `${String(hook.events.length)} event${hook.events.length === 1 ? "" : "s"}`}
                  </p>
                </li>
              );
            }
            const binding = item.binding;
            const connection = connections.find((c) => c.id === binding.connection_id) ?? null;
            const caveat = bindingCaveat(binding, live);
            const confirming = open === `remove:${binding.id}`;
            return (
              <li
                key={item.key}
                className={cn("flex flex-col gap-1.5 p-4", motion)}
                onAnimationEnd={onAnimationEnd}
                data-testid={`pipeline-destination-${binding.id}`}
              >
                <p className="flex items-center gap-1.5 text-sm">
                  <FileOutput className="text-muted-foreground size-4 shrink-0" aria-hidden />
                  <span className="font-medium">
                    {connection ? connectionLabel(connection) : "A connection no longer listed"}
                  </span>
                  <span className="text-muted-foreground text-xs uppercase">{binding.format}</span>
                </p>
                <p className="text-xs">{describeKinds(binding.result_kinds)}</p>
                <p className="text-muted-foreground font-mono text-xs break-all">
                  {connection ? connectionTarget(connection) : ""}
                  {binding.path_template}
                </p>
                <p className="text-xs">{describeTrigger(binding.trigger)}</p>
                {caveat ? (
                  <span className="flex flex-wrap items-center gap-2 text-xs">
                    <StatusChip tone={caveat.tone}>{caveat.label}</StatusChip>
                    <span className="text-muted-foreground">{caveat.detail}</span>
                  </span>
                ) : (
                  <p className="text-muted-foreground text-xs">Nothing delivered yet</p>
                )}
                {isAdmin && !leaving && !confirming && (
                  <div>
                    <Button
                      variant="ghost"
                      data-testid="pipeline-destination-remove"
                      onClick={() => {
                        setError(null);
                        onOpen(`remove:${binding.id}`);
                      }}
                    >
                      <Trash2 /> Remove
                    </Button>
                  </div>
                )}
                {confirming && (
                  <div className="flex flex-wrap items-center gap-2 border-t pt-3">
                    <span className="text-sm">Stop delivering here?</span>
                    <Button
                      variant="destructive"
                      data-testid="pipeline-destination-remove-confirm"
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
                      Remove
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
                )}
              </li>
            );
          })}
        </ul>
      )}

      <div className="flex flex-col gap-3 border-t p-4">
        {isAdmin && open !== "webhook" && open !== "file" && (
          <div className="flex flex-wrap gap-2">
            <Button
              variant="outline"
              data-testid="pipeline-add-webhook-open"
              onClick={() => {
                setError(null);
                onOpen("webhook");
              }}
            >
              <Plus /> Signed webhook
            </Button>
            {live.delivery && (
              <Button
                variant="outline"
                data-testid="pipeline-add-file-open"
                onClick={() => {
                  setError(null);
                  onOpen("file");
                }}
              >
                <Plus /> File destination
              </Button>
            )}
          </div>
        )}
        {open === "webhook" && (
          <AddWebhook
            org={org}
            ds={ds}
            onDone={() => {
              onOpen(null);
            }}
          />
        )}
        {open === "file" && live.delivery && (
          <AddFile
            org={org}
            ds={ds}
            offers={offers}
            onDone={() => {
              onOpen(null);
            }}
          />
        )}
        {!live.delivery && (
          <p className="text-muted-foreground text-xs" data-testid="pipeline-delivery-pending">
            Delivering golden records, duplicate groups and lineage as files to S3, after every run
            or on a schedule, is not switched on yet.
          </p>
        )}
        <p className="text-muted-foreground text-xs">
          Golden records can always be read through the{" "}
          <Link href="/docs/api" className="text-brand-ink underline">
            API
          </Link>
          {isAdmin && (
            <>
              ; webhooks for every dataset are managed under{" "}
              <Link href={`/${org}/settings/webhooks`} className="text-brand-ink underline">
                Webhooks
              </Link>
            </>
          )}
          .
        </p>
        {error && (
          <p className="text-negative text-sm" role="alert">
            {error}
          </p>
        )}
      </div>
    </div>
  );
}
