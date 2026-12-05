// @vitest-environment node
import { describe, expect, it } from "vitest";
import { z } from "zod";

process.env.ERWEB_SESSION_SECRET = "test-session-secret-test-session-secret";
process.env.ERWEB_DATABASE_URL = "pglite://memory";
process.env.ERWEB_CREDENTIAL_KEY = "3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE=";
process.env.ERSERVER_OPERATOR_TOKEN = "test-operator-token";

const { seal, unseal } = await import("@/lib/auth/sealed-cookie");

/**
 * The SSO attempt cookie and #1400's pending identity ride on this. Each case
 * is a way a browser could hand back something we did not write.
 */
const shape = z.object({ state: z.string(), next: z.string().nullable() });
const payload = { state: "s-1", next: "/acme" };

describe("sealed cookies", () => {
  it("round-trip what was sealed", () => {
    expect(unseal("sso", seal("sso", payload, 60), shape)).toEqual(payload);
  });

  it("hide the contents from the browser that holds them", () => {
    const value = seal("sso", { ...payload, state: "visible-if-not-encrypted" }, 60);
    expect(value).not.toContain("visible-if-not-encrypted");
    expect(Buffer.from(value.split(".")[1] ?? "", "base64url").toString("utf8")).not.toContain(
      "visible",
    );
  });

  it("refuse a value sealed for another purpose", () => {
    expect(unseal("pending-identity", seal("sso", payload, 60), shape)).toBeNull();
  });

  it("refuse a value past its own deadline, whatever the cookie's Max-Age did", () => {
    const value = seal("sso", payload, 60);
    expect(unseal("sso", value, shape, Date.now() + 61_000)).toBeNull();
  });

  it.each([
    ["absent", undefined],
    ["empty", ""],
    ["not three parts", "abc.def"],
    ["garbage", "a.b.c"],
  ])("refuse a value that is %s", (_label, value) => {
    expect(unseal("sso", value, shape)).toBeNull();
  });

  it("refuse a value with one bit flipped in the ciphertext", () => {
    const [iv, body, tag] = seal("sso", payload, 60).split(".") as [string, string, string];
    const bytes = Buffer.from(body, "base64url");
    bytes[0] = (bytes[0] ?? 0) ^ 1;
    expect(unseal("sso", [iv, bytes.toString("base64url"), tag].join("."), shape)).toBeNull();
  });

  it("refuse a payload of the wrong shape", () => {
    expect(unseal("sso", seal("sso", { state: 1 }, 60), shape)).toBeNull();
  });
});
