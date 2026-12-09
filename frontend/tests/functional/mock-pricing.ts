import type { Page } from "@playwright/test";

import { pricingFixture } from "../pricing-estimate-fixture";

export async function mockPricing(page: Page) {
  await page.route("**/app-api/pricing/estimate", async (route) => {
    await route.fulfill({ json: pricingFixture(route.request().postDataJSON()) });
  });
}
