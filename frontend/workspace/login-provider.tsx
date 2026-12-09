import { FrontDoorFrame } from "@/components/auth/front-door/front-door-frame";
import { LoginDoorCard } from "@/components/auth/front-door/login-door";
import { LoginScene } from "@/components/auth/front-door/login-scene";
import type { SsoChoice } from "@/lib/domain/sso";

export function ProviderLogin({
  providers,
  signupEnabled,
}: {
  providers: readonly SsoChoice[];
  signupEnabled: boolean;
}) {
  return (
    <FrontDoorFrame door="login" stage={<LoginScene eyebrow="Meridian Supply · E-1042" />}>
      <LoginDoorCard providers={providers} signupEnabled={signupEnabled} serverRedirect />
    </FrontDoorFrame>
  );
}
