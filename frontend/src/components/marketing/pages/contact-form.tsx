"use client";

import { useEffect, useId, useRef, useState } from "react";
import { useSearchParams } from "next/navigation";

import { DocumentLink } from "@/components/document-link";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { CONTACT_INTAKE_PATH, INFO_EMAIL, SUPPORT_EMAIL } from "@/lib/site/contacts";

const MESSAGE_MAX = 2_000;
const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

interface Errors {
  name?: string;
  email?: string;
  message?: string;
}

export function validateContact(values: { name: string; email: string; message: string }): Errors {
  const errors: Errors = {};
  if (values.name.trim() === "") errors.name = "Enter your name.";
  else if (values.name.trim().length > 120) errors.name = "Keep your name under 120 characters.";
  if (values.email.trim() === "") errors.email = "Enter your work email.";
  else if (values.email.trim().length > 254 || !EMAIL.test(values.email.trim()))
    errors.email = "Enter an email address like name@company.com.";
  if (values.message.length > MESSAGE_MAX)
    errors.message = `Keep the message under ${MESSAGE_MAX.toLocaleString("en-US")} characters.`;
  return errors;
}

/**
 * The website contact form (#1394): a same-origin POST to the intake route,
 * which queues the message for delivery to the topic's monitored inbox and
 * answers with a receipt. It renders only while intake is enabled; otherwise
 * the page's direct inbox links are the way in.
 *
 * Consent is the visitor's, explicitly (#1752): the form names what it
 * collects, links the privacy policy, and sends nothing until the visitor
 * agrees to be contacted about the enquiry.
 */
export function ContactForm() {
  return CONTACT_INTAKE_PATH ? <ContactFormFields endpoint={CONTACT_INTAKE_PATH} /> : null;
}

function ContactFormFields({ endpoint }: { endpoint: string }) {
  const initialTopic = useSearchParams().get("topic") === "support" ? "support" : "general";
  const id = useId();
  const [topic, setTopic] = useState(initialTopic);
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [message, setMessage] = useState("");
  const [errors, setErrors] = useState<Errors>({});
  const [consent, setConsent] = useState(false);
  const [consentError, setConsentError] = useState(false);
  const [enabled, setEnabled] = useState(false);
  const [pending, setPending] = useState(false);
  const [outcome, setOutcome] = useState<{ receipt: string } | { error: string } | null>(null);
  const attempt = useRef<{ key: string; payload: string } | null>(null);
  const inFlight = useRef(false);
  const address = topic === "support" ? SUPPORT_EMAIL : INFO_EMAIL;

  useEffect(() => {
    const request = new AbortController();
    void fetch(endpoint, { signal: request.signal, cache: "no-store" })
      .then(async (response) => {
        if (!response.ok) return;
        const config: unknown = await response.json();
        setEnabled(
          typeof config === "object" &&
            config !== null &&
            "enabled" in config &&
            config.enabled === true,
        );
      })
      .catch(() => {
        // Both inboxes remain available directly if intake is unavailable.
      });
    return () => {
      request.abort();
    };
  }, [endpoint]);

  async function onSubmit(event: React.SyntheticEvent<HTMLFormElement>) {
    event.preventDefault();
    if (inFlight.current) return;
    const values = { topic, name: name.trim(), email: email.trim(), message: message.trim() };
    const next = validateContact(values);
    setErrors(next);
    setOutcome(null);
    setConsentError(!consent);
    const first = (["name", "email", "message"] as const).find((field) => next[field]);
    if (first) {
      document.getElementById(`${id}-${first}`)?.focus();
      return;
    }
    if (!consent) {
      document.getElementById(`${id}-consent`)?.focus();
      return;
    }

    const payload = JSON.stringify(values);
    if (attempt.current?.payload !== payload) {
      attempt.current = { key: crypto.randomUUID(), payload };
    }
    inFlight.current = true;
    setPending(true);
    try {
      const response = await fetch(endpoint, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ...values, id: attempt.current.key }),
        signal: AbortSignal.timeout(15_000),
      });
      if (response.status === 202) {
        const result: unknown = await response.json();
        if (
          typeof result !== "object" ||
          result === null ||
          !("receipt" in result) ||
          result.receipt !== attempt.current.key
        ) {
          throw new Error("Missing contact receipt");
        }
        setOutcome({ receipt: attempt.current.key });
        attempt.current = null;
        setName("");
        setEmail("");
        setMessage("");
        setConsent(false);
      } else {
        setOutcome({
          error:
            response.status === 422
              ? "Check your name, email address, and message, then try again."
              : response.status === 429
                ? "Too many attempts. Wait a few minutes or email us directly."
                : "Your submission could not be confirmed. Try again or email us directly.",
        });
      }
    } catch {
      setOutcome({
        error: "Your submission could not be confirmed. Try again or email us directly.",
      });
    } finally {
      inFlight.current = false;
      setPending(false);
    }
  }

  const describedBy = (field: keyof Errors) => (errors[field] ? `${id}-${field}-error` : undefined);

  if (!enabled) return null;

  return (
    <section id="form" className="page-section" aria-labelledby={`${id}-title`}>
      <h2 id={`${id}-title`}>Send a message</h2>
      <form
        noValidate
        onSubmit={(event) => {
          void onSubmit(event);
        }}
        className="grid max-w-xl gap-5"
        data-testid="contact-form"
      >
        <div className="grid gap-2">
          <Label htmlFor={`${id}-topic`}>Topic</Label>
          <select
            id={`${id}-topic`}
            value={topic}
            disabled={pending}
            onChange={(event) => {
              setTopic(event.target.value === "support" ? "support" : "general");
            }}
            className="border-input bg-background focus-visible:ring-ring min-h-11 rounded-md border px-3 text-sm focus-visible:ring-2 focus-visible:outline-none"
          >
            <option value="general">General and sales</option>
            <option value="support">Product and account support</option>
          </select>
        </div>
        <div className="grid gap-2">
          <Label htmlFor={`${id}-name`}>Name</Label>
          <Input
            id={`${id}-name`}
            name="name"
            autoComplete="name"
            disabled={pending}
            value={name}
            aria-invalid={errors.name !== undefined}
            aria-describedby={describedBy("name")}
            onChange={(e) => {
              setName(e.target.value);
            }}
            data-testid="contact-name"
          />
          {errors.name && (
            <p id={`${id}-name-error`} className="text-negative text-sm">
              {errors.name}
            </p>
          )}
        </div>

        <div className="grid gap-2">
          <Label htmlFor={`${id}-email`}>Work email</Label>
          <Input
            id={`${id}-email`}
            name="email"
            type="email"
            autoComplete="email"
            disabled={pending}
            value={email}
            aria-invalid={errors.email !== undefined}
            aria-describedby={describedBy("email")}
            onChange={(e) => {
              setEmail(e.target.value);
            }}
            data-testid="contact-email"
          />
          {errors.email && (
            <p id={`${id}-email-error`} className="text-negative text-sm">
              {errors.email}
            </p>
          )}
        </div>

        <div className="grid gap-2">
          <Label htmlFor={`${id}-message`}>
            Message <span className="text-muted-foreground font-normal">(optional)</span>
          </Label>
          <textarea
            id={`${id}-message`}
            name="message"
            rows={5}
            className="border-input bg-background focus-visible:ring-ring rounded-md border px-3 py-2 text-sm focus-visible:ring-2 focus-visible:outline-none"
            placeholder="How many records, which objects, and what you want to fix."
            disabled={pending}
            value={message}
            aria-invalid={errors.message !== undefined}
            aria-describedby={describedBy("message")}
            onChange={(e) => {
              setMessage(e.target.value);
            }}
            data-testid="contact-message"
          />
          {errors.message && (
            <p id={`${id}-message-error`} className="text-negative text-sm">
              {errors.message}
            </p>
          )}
        </div>

        <p className="text-sm">
          DupeZero receives your name, work email, topic and message to reply to you. Leave out
          customer records, passwords and payment details. Read our{" "}
          <DocumentLink href="/legal/privacy" className="story-text-link">
            privacy policy
          </DocumentLink>
          .
        </p>
        <div className="grid gap-2">
          <label className="flex min-h-11 items-center gap-3 text-sm">
            <input
              id={`${id}-consent`}
              type="checkbox"
              checked={consent}
              disabled={pending}
              aria-invalid={consentError}
              aria-describedby={consentError ? `${id}-consent-error` : undefined}
              onChange={(e) => {
                setConsent(e.target.checked);
                if (e.target.checked) setConsentError(false);
              }}
              data-testid="contact-consent"
            />
            I agree to be contacted about this enquiry (required).
          </label>
          {consentError && (
            <p id={`${id}-consent-error`} className="text-negative text-sm">
              Agree to be contacted so we can reply.
            </p>
          )}
        </div>
        <div>
          <Button type="submit" size="lg" disabled={pending} data-testid="contact-submit">
            {pending ? "Sending…" : "Send message"}
          </Button>
        </div>
        <p role="status" className="text-sm font-medium" data-testid="contact-status">
          {outcome &&
            ("receipt" in outcome ? (
              <>
                We received your message. Your reference is{" "}
                <span className="break-all">{outcome.receipt}</span>.
              </>
            ) : (
              <>
                {outcome.error}{" "}
                <a href={`mailto:${address}`} className="story-text-link">
                  {address}
                </a>
              </>
            ))}
        </p>
      </form>
    </section>
  );
}
