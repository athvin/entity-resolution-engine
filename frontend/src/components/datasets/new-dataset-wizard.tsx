"use client";

import { useState } from "react";
import Link from "next/link";
import { ArrowLeft } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { PageHeader } from "@/components/ui/page-header";
import { BffRequestError } from "@/lib/api/client";
import { ProvisionMark, useProvisionWatched } from "@/components/shell/provision-mark";
import { goldenRecordLabel } from "@/lib/domain/grain";
import { useCreateDataset, useDataset, useDatasets, type EntityType } from "@/lib/query/datasets";
import { SAMPLE_DATASET } from "@/lib/domain/sample-dataset";
import { cn } from "@/lib/utils";

const ENTITY_TYPES: { value: EntityType; label: string; blurb: string }[] = [
  {
    value: "person",
    label: "People",
    blurb: "Contacts, customers, patients — matched on names, emails, phones and addresses.",
  },
  {
    value: "account",
    label: "Accounts",
    blurb: "Companies, households, sites — matched on legal names, domains and addresses.",
  },
];

/**
 * Provisioning progress, then the hand-off.
 *
 * The dataset's row exists from the moment the POST returns, so the name and
 * type are shown immediately and only the state moves. The detail hook polls
 * itself while `provisioning` and stops on its own once active.
 */
function Provisioning({ org, name }: { org: string; name: string }) {
  const dataset = useDataset(org, name);
  const state = dataset.data?.state ?? "provisioning";
  // The flip to active, seen while watching: the receipt plays (#1352). It
  // starts from the create call's answer, provisioning: the first read can
  // already be active, and that is still the flip the wizard showed.
  const watched = useProvisionWatched(state);

  return (
    <div
      className="mx-auto flex w-full max-w-lg min-w-0 flex-col gap-4"
      data-testid="dataset-provisioning"
      data-tour="new-dataset"
    >
      <Card>
        <CardHeader>
          <CardTitle className="flex items-center gap-3 text-lg">
            {name}
            <ProvisionMark state={state} watched={watched} />
          </CardTitle>
          {dataset.data && (
            <p className="text-muted-foreground text-xs" data-testid="dataset-grain">
              {goldenRecordLabel(dataset.data.entity_type)}
            </p>
          )}
          {/* Muted text moves rather than fades (Trap 3). */}
          <CardDescription key={state} className={cn(watched && "motion-safe:animate-rise-in")}>
            {state === "provisioning"
              ? "Creating the dataset’s own lake and starter configuration…"
              : state === "active"
                ? "Ready. Point it at a source and it will start resolving."
                : `State: ${state}`}
          </CardDescription>
        </CardHeader>
      </Card>
      {state === "active" && (
        <div className={cn("flex flex-wrap gap-2", watched && "motion-safe:animate-rise-in")}>
          <Button asChild data-testid="add-first-source" data-tour="add-first-source">
            <Link href={`/${org}/${name}/sources/new`}>Add a source</Link>
          </Button>
          <Button variant="outline" asChild data-testid="open-new-dataset">
            <Link href={`/${org}/${name}/dashboard`}>Open dataset</Link>
          </Button>
          <Button variant="outline" asChild>
            <Link href={`/${org}/datasets`}>Back to datasets</Link>
          </Button>
        </div>
      )}
    </div>
  );
}

/**
 * Create a dataset (`/{org}/datasets/new`).
 *
 * Two decisions, both permanent in practice: the name, which becomes a path
 * segment every bookmark and saved view will carry, and the entity type,
 * which publish and model activation enforce agreement with from then on. So
 * both are stated plainly rather than buried behind defaults.
 */
export function NewDatasetWizard({
  org,
  suggestSample = false,
}: {
  org: string;
  /** The founder tour (#1406): suggest the sample dataset, of the kind of
   * records the founder chose at signup (their first dataset's). */
  suggestSample?: boolean | undefined;
}) {
  const create = useCreateDataset(org);
  const datasets = useDatasets(org);
  const signupType: EntityType =
    datasets.data?.find((dataset) => dataset.name === "default")?.entity_type ?? "person";
  const [error, setError] = useState<string | null>(null);
  const [created, setCreated] = useState<string | null>(null);

  if (created) return <Provisioning org={org} name={created} />;

  return (
    <div
      className="mx-auto flex w-full max-w-lg min-w-0 flex-col gap-4"
      data-testid="new-dataset-form"
      data-tour="new-dataset"
    >
      <div>
        <Link
          href={`/${org}/datasets`}
          className="text-muted-foreground mb-2 inline-flex items-center gap-1 text-sm hover:underline"
        >
          <ArrowLeft className="size-3.5" /> Datasets
        </Link>
        <PageHeader
          title="New dataset"
          description="A dataset gets its own lake, configuration, models and entity ids. Records in it never match against records in another."
        />
      </div>
      <form
        className="grid gap-5"
        onSubmit={(event) => {
          event.preventDefault();
          setError(null);
          const form = new FormData(event.currentTarget);
          // `FormData.get` can hand back a File, which stringifies to
          // "[object Object]" — read each field as a string or not at all.
          const field = (key: string): string => {
            const value = form.get(key);
            return typeof value === "string" ? value : "";
          };
          const name = field("name");
          const displayName = field("display_name");
          const entityType = (field("entity_type") || "person") as EntityType;
          create.mutate(
            {
              name,
              entity_type: entityType,
              // Spread rather than `undefined`: the project runs
              // `exactOptionalPropertyTypes`, so an explicitly-undefined
              // optional field is a type error, not an omitted one.
              ...(displayName === "" ? {} : { display_name: displayName }),
              // The tour's sample, kept out of the allowance (#1787) — only
              // under the name the tour suggested.
              ...(suggestSample && name === SAMPLE_DATASET ? { sample: true as const } : {}),
            },
            {
              onSuccess: (result) => {
                setCreated(result.name);
              },
              onError: (cause) => {
                setError(
                  cause instanceof BffRequestError ? cause.message : "could not create the dataset",
                );
              },
            },
          );
        }}
      >
        <div className="grid gap-2">
          <Label htmlFor="name">Name</Label>
          <Input
            id="name"
            name="name"
            placeholder="accounts"
            pattern="[a-z0-9][a-z0-9_-]*"
            title="lowercase letters, digits, - and _"
            required
            data-testid="dataset-name"
            {...(suggestSample ? { defaultValue: SAMPLE_DATASET } : {})}
          />
          <p className="text-muted-foreground text-xs">
            Used in the address bar: <span className="font-mono">/{org}/&lt;name&gt;</span>. It
            cannot be changed later.
          </p>
        </div>
        <div className="grid gap-2">
          <Label htmlFor="display_name">Label (optional)</Label>
          <Input
            id="display_name"
            name="display_name"
            placeholder="Accounts — EMEA"
            {...(suggestSample ? { defaultValue: "Meridian sample" } : {})}
          />
          <p className="text-muted-foreground text-xs">Shown in the switcher. Editable later.</p>
        </div>
        {/* Keyed by the suggestion, so the founder's choice is checked once
            their first dataset has been read. */}
        <fieldset className="grid gap-2" key={suggestSample ? signupType : "chosen"}>
          <legend className="mb-2 text-sm font-medium">What does it resolve?</legend>
          <div className="grid gap-2">
            {ENTITY_TYPES.map((option, index) => (
              <label
                key={option.value}
                className="hover:bg-accent/50 flex cursor-pointer items-start gap-3 rounded-md border p-3"
              >
                <input
                  type="radio"
                  name="entity_type"
                  value={option.value}
                  defaultChecked={suggestSample ? option.value === signupType : index === 0}
                  // Without this the control renders in the browser's own
                  // accent, a blue that is not the brand's and that no
                  // palette lint can see. Selection takes the brand token.
                  className="accent-brand mt-0.5"
                  data-testid={`entity-type-${option.value}`}
                />
                <span>
                  <span className="block text-sm font-medium">{option.label}</span>
                  <span className="text-muted-foreground block text-xs">{option.blurb}</span>
                  {/* The grain, said where it is chosen (#1612): what one
                      golden record will be, and so what every source must
                      deliver one row of. */}
                  <span
                    className="text-brand-ink mt-1 block font-mono text-[11px]"
                    data-testid={`grain-${option.value}`}
                  >
                    {goldenRecordLabel(option.value)}
                  </span>
                </span>
              </label>
            ))}
          </div>
          <p className="text-muted-foreground text-xs">
            This is the dataset&apos;s grain, fixed at creation. Every source is checked against it
            — one row per entity, a record key that names one row — and the published config and
            every model must agree with it.
          </p>
        </fieldset>
        {error && (
          <p className="text-negative text-sm" role="alert" data-testid="create-dataset-error">
            {error}
          </p>
        )}
        <Button
          type="submit"
          disabled={create.isPending}
          data-er-action="dataset.create"
          data-testid="create-dataset"
        >
          {create.isPending ? "Creating…" : "Create dataset"}
        </Button>
      </form>
    </div>
  );
}
