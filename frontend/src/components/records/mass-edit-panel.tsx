"use client";

import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { ConfirmTyped } from "@/components/ui/confirm-typed";
import { BffRequestError } from "@/lib/api/client";
import { workspaceSearchFieldEdit } from "@/lib/api/workspace-prefix";
import {
  useConfirmFieldEdit,
  useFieldEditOptions,
  useFieldEditPreview,
  type EditIntent,
  type FieldEditPreview,
} from "@/lib/query/bulk-field-edit";
import {
  fetchGoldenIdsMatching,
  GOLDEN_FIELDS,
  useMassUpdate,
  type GoldenField,
} from "@/lib/query/mass-update";

import { useDatasetSlug } from "@/lib/use-dataset-slug";

type ReviewedEdit = { intent: EditIntent } & (
  { kind: "preview"; preview: FieldEditPreview } | { kind: "items"; ids: string[]; capped: boolean }
);
/**
 * Mass-update: set or clear one golden field across every record matching the
 * current search (design §6.1, Cloudingo parity). Steward-only on the server;
 * the typed-count confirm restates the blast radius before applying.
 * Monochrome, like the rest of the app.
 */
export function MassEditPanel({ org, q }: { org: string; q: string }) {
  const ds = useDatasetSlug();
  const [open, setOpen] = useState(false);
  const [selection, setField] = useState<string>(GOLDEN_FIELDS[0]);
  const [value, setValue] = useState("");
  const [clear, setClear] = useState(false);
  const [reviewed, setReviewed] = useState<ReviewedEdit | null>(null);
  const [gathering, setGathering] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [done, setDone] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const massUpdate = useMassUpdate(org, ds);
  const options = useFieldEditOptions(org, ds, open);
  const plan = useFieldEditPreview(org, ds);
  const confirm = useConfirmFieldEdit(org, ds);
  const fields: readonly string[] = workspaceSearchFieldEdit
    ? (options.data?.fields ?? [])
    : GOLDEN_FIELDS;
  const field = fields.includes(selection) ? selection : (fields[0] ?? "");
  const count = reviewed?.kind === "preview" ? reviewed.preview.count : (reviewed?.ids.length ?? 0);
  const capped =
    reviewed?.kind === "preview" ? reviewed.preview.capped : (reviewed?.capped ?? false);
  const reviewedField = reviewed?.intent.attribute ?? field;
  const reviewedClear = reviewed ? reviewed.intent.operation === "clear" : clear;
  const canRetry = reviewed?.kind === "preview" && reviewed.intent.search === q;

  async function review() {
    if (canRetry) {
      setConfirming(true);
      return;
    }
    setGathering(true);
    setError(null);
    setDone(null);
    const intent: EditIntent = clear
      ? { search: q, attribute: field, operation: "clear" }
      : { search: q, attribute: field, operation: "set", value };
    try {
      if (workspaceSearchFieldEdit) {
        const preview = await plan.mutateAsync(intent);
        setReviewed({ kind: "preview", intent, preview });
      } else {
        const { ids, capped } = await fetchGoldenIdsMatching(org, ds, q);
        if (ids.length === 0) {
          setError("No records match the current search.");
          return;
        }
        setReviewed({ kind: "items", ids, capped, intent });
      }
      setConfirming(true);
    } catch (cause) {
      setError(cause instanceof BffRequestError ? cause.message : "could not load records");
    } finally {
      setGathering(false);
    }
  }

  async function apply() {
    if (!reviewed) return;
    const { intent } = reviewed;
    setConfirming(false);
    setError(null);
    try {
      if (reviewed.kind === "preview") {
        const receipt = await confirm.mutateAsync({ intent, version: reviewed.preview.version });
        setDone(
          `Queued ${intent.operation === "clear" ? "clearing" : "updating"} ${intent.attribute} on ${String(receipt.count)} record(s).`,
        );
      } else {
        await massUpdate.mutateAsync(
          reviewed.ids.map((entity_id) => ({
            entity_id,
            attribute: intent.attribute as GoldenField,
            ...(intent.operation === "clear" ? { clear: true } : { value: intent.value }),
          })),
        );
        setDone(
          `${intent.operation === "clear" ? "Cleared" : "Updated"} ${intent.attribute} on ${String(reviewed.ids.length)} record(s).`,
        );
      }
      setReviewed(null);
    } catch (cause) {
      setError(cause instanceof BffRequestError ? cause.message : "mass update failed");
      if (reviewed.kind === "items" || (cause instanceof BffRequestError && cause.status === 409)) {
        setReviewed(null);
      }
    }
  }

  if (!open) {
    return (
      <Button
        variant="outline"
        size="sm"
        className="self-start"
        onClick={() => {
          setOpen(true);
        }}
        data-testid="mass-edit-open"
      >
        Edit a field…
      </Button>
    );
  }

  return (
    <div className="grid gap-3 rounded-md border p-3" data-testid="mass-edit-panel">
      <p className="text-sm font-medium">Set a field across all matching records</p>
      <div className="grid gap-2 sm:grid-cols-[1fr_1.4fr] sm:items-end">
        <div className="grid gap-1.5">
          <Label htmlFor="mass-edit-field">Field</Label>
          <select
            id="mass-edit-field"
            value={field}
            onChange={(event) => {
              setField(event.target.value);
              setReviewed(null);
            }}
            className="border-input bg-background h-9 rounded-md border px-2 text-sm"
            data-testid="mass-edit-field"
          >
            {fields.map((f) => (
              <option key={f} value={f}>
                {f}
              </option>
            ))}
          </select>
        </div>
        <div className="grid gap-1.5">
          <Label htmlFor="mass-edit-value">Value</Label>
          <Input
            id="mass-edit-value"
            value={value}
            disabled={clear}
            onChange={(event) => {
              setValue(event.target.value);
              setReviewed(null);
            }}
            placeholder={clear ? "(cleared)" : "new value"}
            data-testid="mass-edit-value"
          />
        </div>
      </div>
      <label className="flex items-center gap-2 text-sm">
        <input
          type="checkbox"
          checked={clear}
          onChange={(event) => {
            setClear(event.target.checked);
            setReviewed(null);
          }}
          data-testid="mass-edit-clear"
        />
        Clear this field instead of setting a value
      </label>
      <div className="flex items-center gap-2">
        <Button
          size="sm"
          onClick={() => void review()}
          disabled={!field || gathering || massUpdate.isPending || confirm.isPending}
          data-testid="mass-edit-review"
        >
          {gathering ? "Finding records…" : canRetry ? "Retry edit" : "Review & apply"}
        </Button>
        <Button
          variant="ghost"
          size="sm"
          onClick={() => {
            setOpen(false);
            setReviewed(null);
          }}
        >
          Cancel
        </Button>
      </div>
      {options.isError && workspaceSearchFieldEdit && (
        <p className="text-negative text-sm" role="alert">
          Could not load editable fields.
        </p>
      )}
      {error && (
        <p className="text-negative text-sm" role="alert" data-testid="mass-edit-error">
          {error}
        </p>
      )}
      {done && (
        <p className="text-sm" role="status" data-testid="mass-edit-done">
          {done}
        </p>
      )}
      <ConfirmTyped
        open={confirming}
        title={reviewedClear ? `Clear ${reviewedField}` : `Set ${reviewedField}`}
        description={`This ${reviewedClear ? "clears" : "sets"} ${reviewedField} on ${String(count)} record(s)${
          capped ? " (capped at 2000)" : ""
        }. It applies on the next assemble and is auditable. Type the count to confirm.`}
        expected={String(count)}
        confirmLabel={reviewedClear ? "Clear field" : "Set field"}
        onConfirm={() => void apply()}
        onCancel={() => {
          setConfirming(false);
          setReviewed(null);
        }}
      />
    </div>
  );
}
