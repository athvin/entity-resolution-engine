import { createRoot } from "react-dom/client";

import { Providers } from "@/app/providers";
import type { JoinInvite } from "@/components/auth/join-card";
import { bffFetch } from "@/lib/api/client";
import { WELCOME_START, type EntityKind, type Phase } from "@/lib/domain/welcome-beats";
import "@/app/globals.css";

interface Identity {
  email: string;
  name: string | null;
}

interface Offers extends Identity {
  can_found: boolean;
  live: JoinInvite[];
  expired: JoinInvite[];
}

interface WorkspaceResume {
  workspace: {
    email: string;
    person_name: string;
    workspace_name: string;
    entity_type: EntityKind;
    status: { org: string; phase: Phase; failed: boolean };
  };
}

interface Redirect {
  redirect: string;
}

async function render(root: ReturnType<typeof createRoot>) {
  const url = new URL(window.location.href);
  if (url.pathname === "/join") {
    const offers = await bffFetch("/app-api/auth/onboarding/join");
    if ("redirect" in offers) {
      window.location.replace(offers.redirect);
      return;
    }
    const { JoinCard } = await import("@/components/auth/join-card");
    root.render(
      <Providers>
        <JoinCard
          email={offers.email}
          live={offers.live}
          expired={offers.expired}
          canFound={offers.can_found}
        />
      </Providers>,
    );
    return;
  }

  const [org, ...extra] = url.searchParams.getAll("org");
  const path =
    org !== undefined && extra.length === 0
      ? (`/app-api/auth/onboarding/welcome?org=${encodeURIComponent(org)}` as const)
      : "/app-api/auth/onboarding/welcome";
  const response = await bffFetch(path);
  if ("redirect" in response) {
    window.location.replace(response.redirect);
    return;
  }
  const { WelcomeFlow } = await import("@/components/auth/front-door/welcome-flow");
  if ("workspace" in response) {
    const { workspace } = response;
    const { status } = workspace;
    root.render(
      <Providers>
        <WelcomeFlow
          email={workspace.email}
          name={workspace.person_name}
          initial={{
            ...WELCOME_START,
            beat: status.phase === "active" && !status.failed ? "ready" : "provisioning",
            kind: workspace.entity_type,
            name: workspace.workspace_name,
            org: status.org,
            phase: status.phase,
            failed: status.failed,
          }}
        />
      </Providers>,
    );
  } else {
    root.render(
      <Providers>
        <WelcomeFlow email={response.email} name={response.name} />
      </Providers>,
    );
  }
}

const container = document.getElementById("app");
if (container) {
  const root = createRoot(container);
  void render(root).catch(() => {
    root.render(
      <p role="alert">Workspace setup is temporarily unavailable. Reload to try again.</p>,
    );
  });
}

declare module "@/lib/api/contract" {
  interface BffResponseOverrides {
    onboarding_join: ["get /app-api/auth/onboarding/join", Offers | Redirect];
    onboarding_welcome: ["/app-api/auth/onboarding/welcome", Identity | WorkspaceResume | Redirect];
  }
}
