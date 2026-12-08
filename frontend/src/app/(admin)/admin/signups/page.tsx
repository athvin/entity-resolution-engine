import type { Metadata } from "next";

import { SignupsList } from "@/components/admin/signups-list";

export const metadata: Metadata = { title: "Sign-ups" };

export default function AdminSignupsPage() {
  return <SignupsList />;
}
