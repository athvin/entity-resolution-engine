"use client";

import { use } from "react";
import { ConfirmResetForm } from "@/components/auth/confirm-reset-form";

export default function ConfirmResetPage({
  params,
}: {
  params: Promise<{ token: string }>;
}) {
  return <ConfirmResetForm token={use(params).token} />;
}
