import { createRoot } from "react-dom/client";

import { Providers } from "@/app/providers";
import { AcceptInvite } from "@/components/auth/accept-invite";
import { bffFetch } from "@/lib/api/client";
import { linkToken } from "./link-token";
import "@/app/globals.css";

async function renderInvitation(container: HTMLElement) {
  const token = linkToken();
  const options = await bffFetch("/app-api/auth/sign-in-options", {
    signal: AbortSignal.timeout(5_000),
  }).catch(() => null);
  createRoot(container).render(
    <Providers>
      <AcceptInvite token={token ?? ""} providers={options?.providers ?? []} />
    </Providers>,
  );
}

const container = document.getElementById("app");
if (container) void renderInvitation(container);
