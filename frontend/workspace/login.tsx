import { createRoot } from "react-dom/client";

import { Providers } from "@/app/providers";
import { LoginForm } from "@/components/auth/login-form";
import { bffFetch } from "@/lib/api/client";
import type { SsoChoice } from "@/lib/domain/sso";
import "@/app/globals.css";

interface SignInOptions {
  providers: SsoChoice[];
  signupEnabled: boolean;
}

async function renderLogin(container: HTMLElement) {
  const options = await bffFetch("/app-api/auth/sign-in-options", {
    signal: AbortSignal.timeout(5_000),
  }).catch(() => null);
  const frontDoor = options?.providers.length
    ? await import("./login-provider").catch(() => null)
    : null;
  const card =
    frontDoor && options ? <frontDoor.ProviderLogin {...options} /> : <LoginForm serverRedirect />;
  createRoot(container).render(<Providers>{card}</Providers>);
}

const container = document.getElementById("app");
if (container) void renderLogin(container);

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    sign_in_options: ["get /app-api/auth/sign-in-options", SignInOptions];
  }
}
