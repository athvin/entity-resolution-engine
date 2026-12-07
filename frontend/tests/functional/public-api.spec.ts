import { expect, test } from "@playwright/test";

import { ORG } from "./helpers";

/**
 * The public API's door through the built app (#1527): `/v1/…` needs no
 * session, forwards a public-contract call with the caller's key, and refuses
 * the rest before er-server sees it. The mock accepts any bearer; the key
 * checks themselves are er-server's and are unit-tested beside the door.
 */
test.describe("the public API", () => {
  test("a key-authenticated call reaches the API with no session", async ({ request }) => {
    const response = await request.get(`/v1/orgs/${ORG}/usage`, {
      headers: { authorization: "Bearer er_live_functional_test" },
      maxRedirects: 0,
    });
    expect(response.status()).toBe(200);
    expect(await response.json()).toMatchObject({ unit: "records" });
  });

  test("a call with no key is a 401 in the API's own shape, not a login redirect", async ({
    request,
  }) => {
    const response = await request.get(`/v1/orgs/${ORG}/usage`, { maxRedirects: 0 });
    expect(response.status()).toBe(401);
    expect(await response.json()).toHaveProperty("detail");
  });

  test("an operation outside the public contract is refused", async ({ request }) => {
    const response = await request.post("/v1/email", {
      headers: { authorization: "Bearer er_live_functional_test" },
      data: {},
      maxRedirects: 0,
    });
    expect(response.status()).toBe(404);
  });
});
