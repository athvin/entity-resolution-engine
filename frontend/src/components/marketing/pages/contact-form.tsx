"use client";

import { useEffect, useId, useState } from "react";
import Link from "next/link";

import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import { PRICING_CONFIG } from "@/lib/pricing/config";

export function ContactForm() {
  const id = useId();
  const [opened, setOpened] = useState(false);
  const [ready, setReady] = useState(false);
  useEffect(() => {
    setReady(true);
  }, []);

  function openDraft(event: React.SyntheticEvent<HTMLFormElement>) {
    event.preventDefault();
    const message = event.currentTarget.querySelector("textarea")?.value.trim() ?? "";
    window.location.href =
      PRICING_CONFIG.SALES_URL + "?subject=DupeZero%20enquiry&body=" + encodeURIComponent(message);
    setOpened(true);
  }

  return (
    <form
      method="post"
      onSubmit={openDraft}
      className="grid max-w-xl gap-5"
      data-testid="contact-form"
    >
      <div className="grid gap-2">
        <Label htmlFor={id}>Message (optional)</Label>
        <textarea
          id={id}
          rows={5}
          maxLength={2000}
          aria-describedby={id + "-hint"}
          className="border-muted-foreground bg-background focus-visible:ring-ring rounded-md border px-3 py-2 text-base focus-visible:ring-2 focus-visible:outline-none sm:text-sm"
        />
        <p id={id + "-hint"} className="text-muted-foreground text-sm">
          Describe what you need in up to 2,000 characters. Leave out customer records, passwords
          and payment details.
        </p>
      </div>
      <p className="text-sm">
        Your email app will open a draft. If you send it, DupeZero receives your message and the
        sender address for its reply. Read our{" "}
        <Link href="/legal/privacy" className="story-text-link">
          privacy policy
        </Link>
        .
      </p>
      <label className="flex min-h-11 items-center gap-3 text-sm">
        <input type="checkbox" required />I agree to be contacted about this enquiry (required).
      </label>
      <div>
        <Button type="submit" disabled={!ready} size="lg" data-testid="contact-submit">
          Open email draft
        </Button>
      </div>
      <p role="status" className="text-sm" data-testid="contact-status">
        {opened ? "Send the draft from your email app when you are ready." : ""}
      </p>
      <p className="text-muted-foreground text-sm">
        You can also email{" "}
        <a className="story-text-link" href={PRICING_CONFIG.SALES_URL}>
          {PRICING_CONFIG.SALES_URL.replace(/^mailto:/, "")}
        </a>{" "}
        directly.
      </p>
    </form>
  );
}
