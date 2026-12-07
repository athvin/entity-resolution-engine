"use client";

import { useState } from "react";
import { Cable, Trash2 } from "lucide-react";

import { ConnectionForm } from "@/components/connections/connection-form";
import { TrustPolicy } from "@/components/connections/trust-policy";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { StatusChip } from "@/components/ui/status-chip";
import { BffRequestError } from "@/lib/api/client";
import {
  connectionHealth,
  connectionLabel,
  connectionTarget,
  directionLabel,
  directionMeaning,
  providerLabel,
  s3Settings,
  type Connection,
} from "@/lib/domain/connections";
import { relativeTime } from "@/lib/format";
import { useConnections, useDeleteConnection, useTestConnection } from "@/lib/query/connections";
import { effectiveRole, useSession } from "@/lib/query/hooks";
import { useArrivals, useLeaving } from "@/lib/use-motion";
import { useNow } from "@/lib/use-now";
import { cn } from "@/lib/utils";

/**
 * A connection's directions as badges: "In" and "Out", the two sides of a
 * dataset on /integrations. Neutral, because a direction is a fact about the
 * connection rather than a state; the word carries it and the title says
 * what it means.
 */
export function DirectionBadges({ directions }: { directions: readonly string[] }) {
  return (
    <span className="flex gap-1" data-testid="connection-directions">
      {directions.map((direction) => (
        <span
          key={direction}
          title={`${direction}: ${directionMeaning(direction)}`}
          className="bg-muted text-foreground rounded px-1.5 py-0.5 font-mono text-[11px] font-medium tracking-wide uppercase"
        >
          {directionLabel(direction)}
        </span>
      ))}
    </span>
  );
}

/** A connection's health: its last test, said as a chip, a time and what it found. */
function HealthLine({ connection, now }: { connection: Connection; now: Date }) {
  const health = connectionHealth(connection);
  return (
    <div className="flex flex-col gap-1" data-testid="connection-health">
      <span className="flex flex-wrap items-center gap-2 text-xs">
        <StatusChip tone={health.tone}>{health.label}</StatusChip>
        {health.at && (
          <time className="text-muted-foreground" dateTime={health.at} title={health.at}>
            {relativeTime(health.at, now)}
          </time>
        )}
      </span>
      {health.detail && (
        <p className="text-muted-foreground text-xs break-words">{health.detail}</p>
      )}
    </div>
  );
}

/**
 * The Connections page (#1608): every connection this organisation has set
 * up, the directions each may carry and whether its last test passed. A
 * connection is set up once and attached to datasets on their Pipeline, as a
 * source, a destination or both (#1604, #1605).
 *
 * Admins add, test and retire connections here; everyone else reads the
 * list. Credentials never reach this page: er-server lists none, and the
 * Salesforce secret typed into the form goes up once and is never shown.
 */
export function ConnectionsContent({ org }: { org: string }) {
  const connections = useConnections(org);
  const session = useSession();
  const isAdmin = effectiveRole(session.data, org) === "admin";
  const now = useNow();
  const test = useTestConnection(org);
  const remove = useDeleteConnection(org);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [failure, setFailure] = useState<{ id: string; message: string } | null>(null);

  const listed = connections.data;
  const arrivals = useArrivals(listed?.map((c) => c.id));
  const { rows, settle } = useLeaving(listed, (c) => c.id);

  function fail(id: string, cause: unknown) {
    setFailure({
      id,
      message: cause instanceof BffRequestError ? cause.message : "that did not work",
    });
  }

  return (
    <div className="flex w-full flex-col gap-4 lg:gap-6" data-testid="connections-page">
      <Card data-testid="connections-list">
        <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
          <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
            Connections
          </CardTitle>
          <CardDescription>
            A connection is set up once for the organisation and attached to any dataset on its
            Pipeline: as a source it pulls from, a destination its results go to, or both.
          </CardDescription>
        </CardHeader>
        <CardContent className="p-0">
          {connections.isPending ? (
            <Skeleton className="m-4 h-24" />
          ) : connections.isError ? (
            <p className="text-negative p-4 text-sm" role="alert">
              Connections could not be loaded — reload to try again.
            </p>
          ) : rows.length === 0 ? (
            <p className="text-muted-foreground p-4 text-sm" data-testid="connections-empty">
              {isAdmin
                ? "No connections yet — add one below to feed a dataset or receive its results."
                : "No connections yet — an admin of this organisation adds them here."}
            </p>
          ) : (
            <ul className="divide-y">
              {rows.map(({ row: connection, leaving }) => {
                const s3 = s3Settings(connection);
                const target = connectionTarget(connection);
                const label = connectionLabel(connection);
                const busyTesting = test.isPending && test.variables === connection.id;
                return (
                  <li
                    key={connection.id}
                    data-testid={`connection-${connection.id}`}
                    className={cn(
                      "flex flex-col gap-3 p-4 lg:flex-row lg:items-start lg:justify-between lg:gap-6",
                      leaving && "animate-row-leave",
                      !leaving && arrivals.has(connection.id) && "animate-rise-in",
                    )}
                    onAnimationEnd={
                      leaving
                        ? () => {
                            settle(connection.id);
                          }
                        : undefined
                    }
                  >
                    <div className="flex min-w-0 flex-col gap-2">
                      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
                        <Cable className="text-muted-foreground size-4 shrink-0" aria-hidden />
                        <span className="font-medium" data-testid="connection-label">
                          {label}
                        </span>
                        <span className="text-muted-foreground text-sm">
                          {providerLabel(connection.provider)}
                        </span>
                        <DirectionBadges directions={connection.directions} />
                      </div>
                      {target && (
                        <p
                          className="text-muted-foreground font-mono text-xs break-all"
                          data-testid="connection-target"
                        >
                          {target}
                          {label !== connection.name && (
                            <span className="font-sans"> · {connection.name}</span>
                          )}
                        </p>
                      )}
                      {s3?.host_identity && (
                        <p className="text-xs" data-testid="connection-host-identity">
                          Read with this system&apos;s own access, from the S3 location your
                          operator set up for this organisation. It follows that setup, so it is
                          changed there rather than here.
                        </p>
                      )}
                      {s3 && !s3.host_identity && (
                        <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-0.5 text-xs">
                          <dt className="text-muted-foreground">Role</dt>
                          <dd className="font-mono break-all">{s3.role_arn}</dd>
                          <dt className="text-muted-foreground">External ID</dt>
                          <dd className="font-mono break-all" data-testid="connection-external-id">
                            {s3.external_id}
                          </dd>
                          <dt className="text-muted-foreground">Region</dt>
                          <dd className="font-mono">{s3.region}</dd>
                        </dl>
                      )}
                      {s3 && !s3.host_identity && (
                        <details className="text-xs" data-testid="connection-trust">
                          <summary className="cursor-pointer py-3.5 font-medium lg:py-1">
                            Trust policy for this role
                          </summary>
                          <div className="pt-2">
                            <TrustPolicy org={org} externalId={s3.external_id} />
                          </div>
                        </details>
                      )}
                      <HealthLine connection={connection} now={now} />
                      {failure?.id === connection.id && (
                        <p className="text-negative text-sm" role="alert">
                          {failure.message}
                        </p>
                      )}
                    </div>

                    {isAdmin && !leaving && (
                      <div className="flex shrink-0 flex-wrap items-center gap-2">
                        {confirming === connection.id ? (
                          <>
                            <span className="text-sm">Delete {label}?</span>
                            <Button
                              variant="destructive"
                              data-testid="connection-delete-confirm"
                              disabled={remove.isPending}
                              onClick={() => {
                                setFailure(null);
                                remove
                                  .mutateAsync(connection.id)
                                  .then(() => {
                                    setConfirming(null);
                                  })
                                  .catch((cause: unknown) => {
                                    setConfirming(null);
                                    fail(connection.id, cause);
                                  });
                              }}
                            >
                              Delete
                            </Button>
                            <Button
                              variant="ghost"
                              onClick={() => {
                                setConfirming(null);
                              }}
                            >
                              Keep it
                            </Button>
                          </>
                        ) : (
                          <>
                            <Button
                              variant="outline"
                              data-testid="connection-test"
                              disabled={busyTesting}
                              onClick={() => {
                                setFailure(null);
                                test.mutateAsync(connection.id).catch((cause: unknown) => {
                                  fail(connection.id, cause);
                                });
                              }}
                            >
                              {busyTesting ? "Testing…" : "Test"}
                            </Button>
                            {!s3?.host_identity && (
                              <Button
                                variant="ghost"
                                data-testid="connection-delete"
                                aria-label={`Delete ${label}`}
                                onClick={() => {
                                  setFailure(null);
                                  setConfirming(connection.id);
                                }}
                              >
                                <Trash2 /> Delete
                              </Button>
                            )}
                          </>
                        )}
                      </div>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
        </CardContent>
      </Card>

      {isAdmin ? (
        <ConnectionForm org={org} />
      ) : (
        session.data && (
          <p className="text-muted-foreground text-sm" data-testid="connections-admin-only">
            Only an admin of this organisation adds, tests or deletes connections.
          </p>
        )
      )}
    </div>
  );
}
