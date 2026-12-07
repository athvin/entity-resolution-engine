"use client";

import { ArrowRight } from "lucide-react";

import { Skeleton } from "@/components/ui/skeleton";
import { attributeLabel } from "@/lib/domain/attributes";
import type { SurvivorshipPreview } from "@/lib/query/survivorship-preview";
import { cn } from "@/lib/utils";

/**
 * A sample of real golden records under the draft rules, beside the rules
 * (#1616).
 *
 * Each field shows what wins now and what would win under the edits, with the
 * source and the rule that chose it — the rule is the part that answers "why",
 * and a field whose value stays but whose winning source moves is shown too,
 * because a source-trust edit is exactly that change. A field that changes is
 * said in words ("changes"), not only by weight, so the difference survives
 * without colour.
 */
export function SurvivorshipPreviewPanel({
  preview,
  pending,
  failure,
}: {
  preview: SurvivorshipPreview | undefined;
  pending: boolean;
  failure: string | null;
}) {
  if (failure !== null) {
    return (
      <p className="text-negative text-xs" role="alert" data-testid="survivorship-preview-error">
        {failure}
      </p>
    );
  }
  if (preview === undefined) {
    return pending ? (
      <Skeleton className="h-40 w-full" data-testid="survivorship-preview-loading" />
    ) : null;
  }
  if (preview.entities.length === 0) {
    return (
      <p className="text-muted-foreground text-xs" data-testid="survivorship-preview-empty">
        Nothing to preview yet: no entity in this dataset has more than one record, so every golden
        field has exactly one candidate.
      </p>
    );
  }
  return (
    <div
      className={cn("flex flex-col gap-3", pending && "opacity-60")}
      aria-busy={pending}
      data-testid="survivorship-preview"
    >
      <p className="text-muted-foreground text-xs" data-testid="survivorship-preview-summary">
        {preview.changed_entities === 0
          ? `Your edits change no golden value in these ${String(preview.sampled)} records.`
          : `Your edits change ${String(preview.changed_fields)} field${preview.changed_fields === 1 ? "" : "s"} in ${String(preview.changed_entities)} of ${String(preview.sampled)} sampled golden records.`}
      </p>
      {preview.entities.map((entity) => (
        <div
          key={entity.entity_id}
          className="rounded-md border"
          data-testid={`preview-entity-${entity.entity_id}`}
        >
          <div className="text-muted-foreground flex items-center justify-between border-b px-3 py-1.5 font-mono text-[11px]">
            <span className="truncate">{entity.entity_id}</span>
            <span className="shrink-0">{entity.members} records</span>
          </div>
          <table className="w-full text-xs">
            <tbody>
              {entity.fields
                .filter((field) => field.current_value !== null || field.proposed_value !== null)
                .map((field) => {
                  const sourceMoved =
                    !field.changed && field.current_source !== field.proposed_source;
                  return (
                    <tr
                      key={field.column}
                      className={cn("border-b last:border-b-0", field.changed && "font-medium")}
                      data-testid={`preview-field-${entity.entity_id}-${field.column}`}
                      data-changed={field.changed ? "true" : "false"}
                    >
                      <th
                        scope="row"
                        className="text-muted-foreground w-28 px-3 py-1 text-left font-normal"
                      >
                        {attributeLabel(field.column)}
                      </th>
                      <td className="px-3 py-1 break-all">
                        {field.changed ? (
                          <span className="inline-flex flex-wrap items-center gap-1">
                            <span className="text-muted-foreground line-through">
                              {field.current_value ?? "—"}
                            </span>
                            <ArrowRight className="size-3 shrink-0" aria-label="becomes" />
                            <span>{field.proposed_value ?? "—"}</span>
                          </span>
                        ) : (
                          (field.proposed_value ?? "—")
                        )}
                      </td>
                      <td className="text-muted-foreground px-3 py-1 text-right whitespace-nowrap">
                        {field.changed && (
                          <span className="text-foreground mr-1 font-mono text-[10px] uppercase">
                            changes
                          </span>
                        )}
                        {sourceMoved && (
                          <span className="mr-1 font-mono text-[10px] uppercase">source moves</span>
                        )}
                        {field.proposed_source ?? "—"} · {field.proposed_rule ?? "—"}
                      </td>
                    </tr>
                  );
                })}
            </tbody>
          </table>
        </div>
      ))}
    </div>
  );
}
