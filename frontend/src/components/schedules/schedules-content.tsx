"use client";

import { useState } from "react";
import Link from "next/link";
import { CalendarClock, Trash2 } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Skeleton } from "@/components/ui/skeleton";
import { PageHeader } from "@/components/ui/page-header";
import { BffRequestError } from "@/lib/api/client";
import { carries, connectionLabel, hostOf } from "@/lib/domain/connections";
import { describeCron } from "@/lib/domain/cron";
import { jobKindLabel } from "@/lib/domain/run-kinds";
import { SCHEDULE_KINDS, describeSchedule, scheduleParams } from "@/lib/domain/schedule-kinds";
import { useConnections } from "@/lib/query/connections";
import { effectiveRole, useSession } from "@/lib/query/hooks";
import {
  useCreateSchedule,
  useDeleteSchedule,
  useSchedules,
  useSources,
  useToggleSchedule,
} from "@/lib/query/steward";
import { CronBuilder } from "./cron-builder";
import { useDatasetSlug } from "@/lib/use-dataset-slug";

const SELECT =
  "border-input bg-background h-11 w-full min-w-0 rounded-md border px-3 text-sm lg:h-9";

/** Standard objects offered as suggestions; any API name, custom ones too, is accepted. */
const SALESFORCE_OBJECTS = ["Account", "Contact", "Lead"] as const;

/** The origin label per schedule source; system rows are never editable. */
function originLabel(source: string): string {
  if (source === "config:correction_pass") return "config (correction pass)";
  if (source === "system:lake_maintain") return "system (weekly maintenance)";
  // A source binding's cadence (#1605): changed or removed on the Pipeline.
  if (source === "binding") return "pipeline";
  return source === "api" ? "manual" : source;
}

export function SchedulesContent({ org }: { org: string }) {
  const ds = useDatasetSlug();
  const schedules = useSchedules(org, ds);
  const create = useCreateSchedule(org, ds);
  const remove = useDeleteSchedule(org, ds);
  const toggle = useToggleSchedule(org, ds);
  const session = useSession();
  const isAdmin = effectiveRole(session.data, org) === "admin";
  const [error, setError] = useState<string | null>(null);
  const [cron, setCron] = useState("0 6 * * *");
  const [kind, setKind] = useState<string>(SCHEDULE_KINDS[0]?.kind ?? "run_all_incremental");
  const isPull = kind === "extract";
  // A listed pull is described by its connection's NAME, so the connections
  // load for any reader once one is on the screen; otherwise only once an
  // admin starts composing a pull.
  const listsPull = (schedules.data ?? []).some((schedule) => schedule.kind === "extract");
  const connections = useConnections(org, (isAdmin && isPull) || listsPull);
  const sources = useSources(org, ds, isAdmin && isPull);
  // The list carries every provider since #1604; a pull reads Salesforce, and
  // only through a connection allowed to carry data in.
  const connectionRows = (connections.data ?? []).filter(
    (connection) => connection.provider === "salesforce" && carries(connection, "ingress"),
  );
  const sourceRows = sources.data?.sources ?? [];
  const pullBlocked =
    isPull &&
    (connections.isPending ||
      sources.isPending ||
      connectionRows.length === 0 ||
      sourceRows.length === 0);
  const hint = SCHEDULE_KINDS.find((entry) => entry.kind === kind)?.hint ?? null;

  return (
    <div
      className="mx-auto flex w-full max-w-4xl min-w-0 flex-col gap-4 lg:gap-6"
      data-testid="schedules-page"
    >
      <PageHeader title="Schedules" description="When updates run on their own." />

      {schedules.isPending ? (
        <Skeleton className="h-40 w-full" />
      ) : (
        <Card data-testid="schedules-table">
          <CardContent className="overflow-x-auto p-0">
            {(schedules.data ?? []).length === 0 ? (
              <p className="text-muted-foreground p-8 text-center text-sm">
                No schedules — nightly automation starts here.
              </p>
            ) : (
              <table className="w-full min-w-[40rem] text-sm">
                <thead>
                  <tr className="text-muted-foreground border-b text-left text-xs uppercase">
                    <th className="px-4 py-2.5 font-medium">Kind</th>
                    <th className="px-4 py-2.5 font-medium">When</th>
                    <th className="px-4 py-2.5 font-medium">Origin</th>
                    <th className="px-4 py-2.5 font-medium">Last fired</th>
                    <th className="px-4 py-2.5 font-medium">Enabled</th>
                    <th className="px-4 py-2.5 text-right font-medium" />
                  </tr>
                </thead>
                <tbody>
                  {(schedules.data ?? []).map((schedule) => {
                    const system = schedule.source !== "api";
                    const label = jobKindLabel(schedule.kind);
                    const words = describeCron(schedule.cron);
                    const what = describeSchedule(
                      schedule.kind,
                      schedule.params,
                      connections.data ?? null,
                    );
                    return (
                      <tr
                        key={schedule.id}
                        className="border-b last:border-0"
                        data-testid={`schedule-${schedule.kind}`}
                      >
                        <td className="px-4 py-2.5">
                          <span className="flex items-start gap-2">
                            <CalendarClock className="text-muted-foreground mt-0.5 size-4 shrink-0" />
                            <span className="flex flex-col">
                              <span className="font-medium">{label}</span>
                              {what && (
                                <span
                                  className="text-sm"
                                  data-testid={`schedule-what-${schedule.id}`}
                                >
                                  {what}
                                </span>
                              )}
                              {/* The raw kind stays one step away, never removed. */}
                              <span className="text-muted-foreground font-mono text-xs">
                                {schedule.kind}
                              </span>
                            </span>
                          </span>
                        </td>
                        <td className="px-4 py-2.5">
                          <span className="flex flex-col">
                            {words && (
                              <span
                                className="whitespace-nowrap"
                                data-testid={`schedule-words-${schedule.kind}`}
                              >
                                {words}
                              </span>
                            )}
                            <span
                              className={
                                words
                                  ? "text-muted-foreground font-mono text-xs whitespace-nowrap"
                                  : "font-mono text-xs whitespace-nowrap"
                              }
                            >
                              {schedule.cron}
                            </span>
                          </span>
                        </td>
                        <td className="text-muted-foreground px-4 py-2.5 text-xs">
                          {originLabel(schedule.source)}
                        </td>
                        <td className="text-muted-foreground px-4 py-2.5 text-xs">
                          {schedule.last_enqueued_at ?? "never"}
                        </td>
                        <td className="px-4 py-2.5">
                          <button
                            type="button"
                            role="switch"
                            aria-checked={schedule.enabled}
                            // The switch has no visible text — its state is the
                            // thumb position — so the name must come from here
                            // or a screen reader hears an anonymous control
                            // (the first violation the #767 sweep caught).
                            aria-label={`${schedule.enabled ? "Disable" : "Enable"} the ${label} schedule`}
                            disabled={!isAdmin || system || toggle.isPending}
                            data-testid={`schedule-toggle-${schedule.kind}`}
                            onClick={() => {
                              toggle.mutate({
                                scheduleId: schedule.id,
                                enabled: !schedule.enabled,
                              });
                            }}
                            className="bg-muted aria-checked:bg-primary relative h-5 w-9 rounded-full transition-colors disabled:opacity-40"
                          >
                            <span
                              className={
                                "bg-background absolute top-0.5 left-0.5 size-4 rounded-full shadow transition-transform " +
                                (schedule.enabled ? "translate-x-4" : "")
                              }
                            />
                          </button>
                        </td>
                        <td className="px-4 py-2.5 text-right">
                          {isAdmin && !system && (
                            <Button
                              variant="ghost"
                              size="icon"
                              aria-label={`Delete the ${label} schedule`}
                              onClick={() => {
                                remove.mutate(schedule.id);
                              }}
                            >
                              <Trash2 className="size-4" />
                            </Button>
                          )}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            )}
          </CardContent>
        </Card>
      )}

      {isAdmin && (
        <Card data-testid="new-schedule">
          <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
            <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
              New schedule
            </CardTitle>
          </CardHeader>
          <CardContent className="p-4 pt-2 lg:p-6 lg:pt-2">
            <form
              className="flex flex-col gap-3"
              onSubmit={(event) => {
                event.preventDefault();
                setError(null);
                const form = new FormData(event.currentTarget);
                const field = (name: string) => {
                  const value = form.get(name);
                  return typeof value === "string" ? value : "";
                };
                const composed = scheduleParams(kind, {
                  connection_id: field("connection_id"),
                  object: field("object"),
                  source: field("source"),
                  mode: field("mode"),
                });
                if (!composed.ok) {
                  setError(composed.error);
                  return;
                }
                create.mutate(
                  { kind, cron, params: composed.params },
                  {
                    onError: (cause) => {
                      setError(
                        cause instanceof BffRequestError ? cause.message : "creation failed",
                      );
                    },
                  },
                );
              }}
            >
              <div className="grid gap-1.5 sm:max-w-xs">
                <Label htmlFor="kind">Kind</Label>
                <select
                  id="kind"
                  name="kind"
                  value={kind}
                  onChange={(event) => {
                    setKind(event.target.value);
                    setError(null);
                  }}
                  className={SELECT}
                  data-testid="schedule-kind"
                >
                  {SCHEDULE_KINDS.map((entry) => (
                    <option key={entry.kind} value={entry.kind}>
                      {entry.label}
                    </option>
                  ))}
                </select>
              </div>
              {hint && (
                <p className="text-muted-foreground text-sm" data-testid="schedule-kind-hint">
                  {hint}
                </p>
              )}

              {isPull && (
                <fieldset className="grid gap-3 sm:grid-cols-2" data-testid="schedule-pull-fields">
                  <legend className="sr-only">What to pull</legend>
                  <div className="grid min-w-0 gap-1.5">
                    <Label htmlFor={connectionRows.length > 0 ? "schedule-connection" : undefined}>
                      Salesforce connection
                    </Label>
                    {connections.isPending ? (
                      <Skeleton className="h-11 w-full lg:h-9" />
                    ) : connectionRows.length === 0 ? (
                      <p
                        className="text-muted-foreground text-sm"
                        data-testid="schedule-no-connection"
                      >
                        {connections.isError ? (
                          "Connections could not be loaded — reload to try again."
                        ) : (
                          <>
                            No Salesforce connection yet —{" "}
                            <Link
                              href={`/${org}/settings/connections`}
                              className="text-brand-ink underline"
                            >
                              add one under Connections
                            </Link>
                            , and it appears here.
                          </>
                        )}
                      </p>
                    ) : (
                      <select
                        id="schedule-connection"
                        name="connection_id"
                        className={SELECT}
                        data-testid="schedule-connection"
                      >
                        {connectionRows.map((connection) => (
                          <option key={connection.id} value={connection.id}>
                            {connectionLabel(connection)} · {hostOf(connection.instance_url ?? "")}
                          </option>
                        ))}
                      </select>
                    )}
                  </div>
                  <div className="grid min-w-0 gap-1.5">
                    <Label htmlFor="schedule-object">Salesforce object</Label>
                    <Input
                      id="schedule-object"
                      name="object"
                      list="schedule-objects"
                      placeholder="Account"
                      autoComplete="off"
                      spellCheck={false}
                      data-testid="schedule-object"
                    />
                    <datalist id="schedule-objects">
                      {SALESFORCE_OBJECTS.map((name) => (
                        <option key={name} value={name} />
                      ))}
                    </datalist>
                  </div>
                  <div className="grid min-w-0 gap-1.5">
                    <Label htmlFor={sourceRows.length > 0 ? "schedule-source" : undefined}>
                      Lands in source
                    </Label>
                    {sources.isPending ? (
                      <Skeleton className="h-11 w-full lg:h-9" />
                    ) : sourceRows.length === 0 ? (
                      <p className="text-muted-foreground text-sm" data-testid="schedule-no-source">
                        No sources in this dataset yet —{" "}
                        <Link href={`/${org}/${ds}/sources`} className="text-brand-ink underline">
                          add one under Sources
                        </Link>{" "}
                        first.
                      </p>
                    ) : (
                      <select
                        id="schedule-source"
                        name="source"
                        className={SELECT}
                        data-testid="schedule-source"
                      >
                        {sourceRows.map((source) => (
                          <option key={source.name} value={source.name}>
                            {source.name}
                          </option>
                        ))}
                      </select>
                    )}
                  </div>
                  <div className="grid min-w-0 gap-1.5">
                    <Label htmlFor="schedule-mode">Each pull fetches</Label>
                    <select
                      id="schedule-mode"
                      name="mode"
                      defaultValue="incremental"
                      className={SELECT}
                      data-testid="schedule-mode"
                    >
                      <option value="incremental">Records changed since the last pull</option>
                      <option value="full">Every record</option>
                    </select>
                  </div>
                </fieldset>
              )}

              {/* The cron is composed, shown raw, and previewed before it exists. */}
              <CronBuilder value={cron} onChange={setCron} />

              <div className="flex flex-wrap items-center gap-3">
                <Button
                  type="submit"
                  disabled={create.isPending || pullBlocked}
                  data-testid="schedule-create"
                >
                  Create
                </Button>
                {error && (
                  <p className="text-negative text-sm" role="alert">
                    {error}
                  </p>
                )}
              </div>
            </form>
          </CardContent>
        </Card>
      )}
    </div>
  );
}
