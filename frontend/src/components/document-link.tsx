import type { ComponentProps } from "react";

import staticDocuments from "@/lib/site/static-documents.json";

export function isStaticDocument(href: string) {
  const [path = ""] = href.split(/[?#]/, 1);
  return Object.hasOwn(staticDocuments, path);
}

// Use a document request for routes served outside the Next.js router.
export function DocumentLink(props: ComponentProps<"a">) {
  return <a {...props} />;
}
