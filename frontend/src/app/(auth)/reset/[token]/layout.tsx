import type { Metadata } from "next";

export const metadata: Metadata = {
  title: "Set a new password",
  robots: { index: false },
  referrer: "no-referrer",
};

export default function ResetLinkLayout({ children }: { children: React.ReactNode }) {
  return children;
}
