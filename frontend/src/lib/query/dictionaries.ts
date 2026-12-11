"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";

export interface IgnoreWord {
  word: string;
  dictionary: string;
}

const key = (org: string, ds: string) => ["org", org, "ds", ds, "ignore-words"] as const;
const path = (org: string, ds: string) => `/api/orgs/${org}/datasets/${ds}/ignore-words` as const;

export function useIgnoreWords(org: string, ds: string) {
  return useQuery({
    queryKey: key(org, ds),
    queryFn: () => bffFetch(path(org, ds)),
  });
}

export function useSaveIgnoreWords(org: string, ds: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (rows: IgnoreWord[]) =>
      bffFetch(path(org, ds), {
        method: "PUT",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ rows }),
      }),
    onSuccess: (result) => {
      client.setQueryData(key(org, ds), { rows: result.rows });
    },
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    dictionaries_read: [
      `/api/orgs/${string}/datasets/${string}/ignore-words`,
      { rows: IgnoreWord[] },
    ];
    dictionaries_write: [
      `put /api/orgs/${string}/datasets/${string}/ignore-words`,
      { rows: IgnoreWord[] },
    ];
  }
}
