"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { bffFetch } from "@/lib/api/client";
import { queryKeys } from "./keys";

export type OrgRole = "viewer" | "steward" | "admin";

export interface MemberRow {
  user_id: string;
  email: string;
  display_name: string;
  role: OrgRole;
  joined_at: string;
}

export interface PendingInvite {
  invite_id: string;
  email: string;
  role: OrgRole;
  invited_by: string;
  expires_at: string;
}

const membersKey = (org: string) => [...queryKeys.org(org), "members"] as const;

export function useMembers(org: string) {
  return useQuery({
    queryKey: membersKey(org),
    queryFn: () =>
      bffFetch<{ members: MemberRow[]; invites: PendingInvite[] }>(`/api/orgs/${org}/members`),
  });
}

export interface InviteResult {
  invite_id: string;
  expires_at: string;
  /** Always returned so an admin can hand the link over directly. */
  link: string;
  emailed: boolean;
  /** True where the invitee can sign in with Google instead of using the link. */
  google?: boolean;
}

export function useInviteMember(org: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: { email: string; role: OrgRole }) =>
      bffFetch<InviteResult>(`/api/orgs/${org}/members`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body),
      }),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: membersKey(org) });
    },
  });
}

export function useChangeMemberRole(org: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ userId, role }: { userId: string; role: OrgRole }) =>
      bffFetch<{ user_id: string; role: OrgRole }>(`/api/orgs/${org}/members/${userId}`, {
        method: "PATCH",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ role }),
      }),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: membersKey(org) });
    },
  });
}

export function useRemoveMember(org: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (userId: string) =>
      bffFetch<{ removed: boolean }>(`/api/orgs/${org}/members/${userId}`, { method: "DELETE" }),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: membersKey(org) });
    },
  });
}

export function useChangePassword() {
  return useMutation({
    mutationFn: (body: { current_password: string; new_password: string }) =>
      bffFetch<{ changed: boolean }>("/api/auth/password", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body),
      }),
  });
}

export interface LinkedIdentity {
  id: string;
  provider: string;
  email_at_link: string;
  created_at: string;
  last_login_at: string | null;
}

export interface SignInMethods {
  identities: LinkedIdentity[];
  has_password: boolean;
  google_available: boolean;
}

/** Your own sign-in methods: linked identities, and whether you have a password. */
export function useSignInMethods() {
  return useQuery({
    queryKey: queryKeys.identities(),
    queryFn: () => bffFetch<SignInMethods>("/api/auth/identities"),
  });
}

/** Your own email choices (#1847). */
export interface EmailPreferences {
  product_updates: boolean;
  /** When the current opt-in was given; null when not opted in. */
  since: string | null;
}

export function useEmailPreferences() {
  return useQuery({
    queryKey: queryKeys.emailPreferences(),
    queryFn: () => bffFetch<EmailPreferences>("/api/me/email-preferences"),
  });
}

/** Opt in or withdraw — the same call either way. */
export function useSetEmailPreferences() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (productUpdates: boolean) =>
      bffFetch<EmailPreferences>("/api/me/email-preferences", {
        method: "PUT",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ product_updates: productUpdates }),
      }),
    onSuccess: (data) => {
      queryClient.setQueryData(queryKeys.emailPreferences(), data);
    },
  });
}

export function useUnlinkIdentity() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: string) =>
      bffFetch<{ unlinked: boolean }>("/api/auth/identities", {
        method: "DELETE",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ id }),
      }),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: queryKeys.identities() }),
  });
}
