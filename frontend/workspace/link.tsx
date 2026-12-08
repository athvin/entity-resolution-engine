// Navigation from a static page also reaches routes served by the previous web build.
import type { ComponentPropsWithRef } from "react";

export default function Link(props: ComponentPropsWithRef<"a">) {
  return <a {...props} />;
}
