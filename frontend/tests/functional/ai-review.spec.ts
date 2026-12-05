import { expect, test } from "@playwright/test";

import { DS, login, ORG, triageOrg, USERS } from "./helpers";

// The review screen's "Decided by AI" tab (#1613): every decision the model
// made under the dataset's review policy, attributed, with its reasoning and
// an Undo. The mock seeds two decisions per org on pairs outside the inbox —
// one standing, one already undone — so nothing here moves the queue.
test.describe("decided by AI", () => {
  test("names the model, shows its reasoning, and gives a viewer no Undo", async ({ page }) => {
    await login(page, USERS.viewer);
    await page.goto(`/${ORG}/${DS}/reviews`);
    await page.getByTestId("tab-ai").click();

    const standing = page.getByTestId("ai-decision-01jmaidec00002");
    await expect(standing.getByTestId("ai-decision-label")).toHaveText("Decided by AI");
    await expect(standing.getByTestId("ai-decision-resolution")).toContainText("same entity");
    await expect(standing.getByTestId("ai-decision-confidence")).toHaveText("96% sure");
    await expect(standing.getByTestId("ai-decision-model")).toHaveText("claude-opus-5-5");
    await expect(standing.getByTestId("ai-decision-reasoning")).toContainText(
      "The email addresses are identical",
    );
    // Reading a decision is a viewer's; undoing one is a steward's.
    await expect(standing.getByTestId("ai-decision-undo")).toHaveCount(0);

    const undone = page.getByTestId("ai-decision-01jmaidec00001");
    await expect(undone.getByTestId("ai-decision-resolution")).toContainText("different entities");
    await expect(undone.getByTestId("ai-decision-undone")).toContainText(
      "Undone by user:steward@acme.dev",
    );
  });

  test("a steward undoes a decision and it says so", async ({ page }, testInfo) => {
    const org = triageOrg(testInfo.project.name);
    await login(page, USERS.steward);
    await page.goto(`/${org}/${DS}/reviews`);
    await page.getByTestId("tab-ai").click();

    const standing = page.getByTestId("ai-decision-01jmaidec00002");
    await standing.getByTestId("ai-decision-undo").click();
    await expect(standing.getByTestId("ai-decision-undone")).toContainText("back in the queue");
    await expect(standing.getByTestId("ai-decision-undo")).toHaveCount(0);
  });
});
