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
    queryFn: () => bffFetch(`/api/orgs/${org}/members`),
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
      bffFetch(`/api/orgs/${org}/members`, {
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
      bffFetch(`/api/orgs/${org}/members/${userId}`, {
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
      bffFetch(`/api/orgs/${org}/members/${userId}`, { method: "DELETE" }),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: membersKey(org) });
    },
  });
}

export function useChangePassword() {
  return useMutation({
    mutationFn: (body: { current_password: string; new_password: string }) =>
      bffFetch("/api/auth/password", {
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
    queryFn: () => bffFetch("/api/auth/identities"),
  });
}

export function useUnlinkIdentity() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: string) =>
      bffFetch("/api/auth/identities", {
        method: "DELETE",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ id }),
      }),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: queryKeys.identities() }),
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    r_3f6ea8f7c8e30f70: [
      `/api/orgs/${string}/members`,
      { members: MemberRow[]; invites: PendingInvite[] },
    ];
    r_bdd471d09bd150c7: [`post /api/orgs/${string}/members`, InviteResult];
    r_403d93aae2d1800d: [
      `patch /api/orgs/${string}/members/${string}`,
      { user_id: string; role: OrgRole },
    ];
    r_88ac9341495b95b6: [`delete /api/orgs/${string}/members/${string}`, { removed: boolean }];
    r_75585c08b00c28ed: [`post /api/auth/password`, { changed: boolean }];
    r_e3d6226807ad8439: [`/api/auth/identities`, SignInMethods];
    r_66b2a22c6b159c15: [`delete /api/auth/identities`, { unlinked: boolean }];
  }
}
