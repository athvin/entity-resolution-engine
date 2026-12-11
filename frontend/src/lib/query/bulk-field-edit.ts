"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import { workspaceSearchFieldEdit } from "@/lib/api/workspace-prefix";
import { queryKeys } from "./keys";

export type EditIntent = {
  search: string;
  attribute: string;
} & ({ operation: "set"; value: string } | { operation: "clear" });

interface FieldOptions {
  fields: string[];
}

interface FieldEditScope {
  count: number;
  capped: boolean;
}

export interface FieldEditPreview extends FieldEditScope {
  version: string;
}

interface FieldEditReceipt extends FieldEditScope {
  apply_job: string;
}

function base(org: string, dataset: string) {
  return `/app-api/orgs/${org}/datasets/${dataset}/results/field-edit` as const;
}

export function useFieldEditOptions(org: string, dataset: string, open: boolean) {
  return useQuery({
    queryKey: [...queryKeys.org(org), dataset, "editable-golden-fields"],
    queryFn: () => bffFetch(`${base(org, dataset)}/fields`),
    enabled: open && workspaceSearchFieldEdit,
  });
}

export function useFieldEditPreview(org: string, dataset: string) {
  return useMutation({
    mutationFn: (intent: EditIntent) =>
      bffFetch(`${base(org, dataset)}/preview`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(intent),
      }),
  });
}

export function useConfirmFieldEdit(org: string, dataset: string) {
  const cache = useQueryClient();
  return useMutation({
    mutationFn: ({ intent, version }: { intent: EditIntent; version: string }) =>
      bffFetch(`${base(org, dataset)}/confirm`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ ...intent, version }),
      }),
    onSuccess: () => {
      void cache.invalidateQueries({ queryKey: [...queryKeys.org(org), "staged"] });
      void cache.invalidateQueries({ queryKey: queryKeys.jobs(org, dataset) });
    },
  });
}

type WorkspaceFieldEdit = `/app-api/orgs/${string}/datasets/${string}/results/field-edit`;

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    field_edit_options: [`${WorkspaceFieldEdit}/fields`, FieldOptions];
    field_edit_preview: [`post ${WorkspaceFieldEdit}/preview`, FieldEditPreview];
    field_edit_confirm: [`post ${WorkspaceFieldEdit}/confirm`, FieldEditReceipt];
  }
}
