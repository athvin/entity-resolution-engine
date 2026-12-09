import type { ComponentProps } from "react";

// Use a document request for routes served outside the Next.js router.
export function DocumentLink(props: ComponentProps<"a">) {
  return <a {...props} />;
}
