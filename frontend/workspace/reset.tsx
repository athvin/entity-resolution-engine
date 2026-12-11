import { createRoot } from "react-dom/client";

import { Providers } from "@/app/providers";
import { ConfirmResetForm } from "@/components/auth/confirm-reset-form";
import { RequestResetForm } from "@/components/auth/request-reset-form";
import { bffFetch } from "@/lib/api/client";
import "@/app/globals.css";

async function renderReset(container: HTMLElement) {
  const token = window.location.pathname.split("/")[2];
  const google =
    token === undefined &&
    (await bffFetch("/app-api/auth/sign-in-options", {
      signal: AbortSignal.timeout(5_000),
    })
      .then(({ providers }) => providers.some(({ id }) => id === "google"))
      .catch(() => false));
  const form = token ? (
    <ConfirmResetForm token={token} />
  ) : (
    <RequestResetForm google={google} />
  );
  createRoot(container).render(<Providers>{form}</Providers>);
}

const container = document.getElementById("app");
if (container) void renderReset(container);
