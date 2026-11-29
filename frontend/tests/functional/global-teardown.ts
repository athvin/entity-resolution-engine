import { existsSync, readFileSync } from "node:fs";

import { writeProblems, type WriteRecord } from "../support/contract-shape";

/**
 * The contract gate on the mock's write responses (#1354): every response the
 * mock erserver sent to a write during this run, checked against the API
 * contract's schema for that operation (`tests/support/contract-shape.ts`).
 * A shape the contract does not declare fails the tier, because the UI built
 * against it would show one thing here and another in production.
 *
 * Runs once per run, after every test, so in CI once per shard, each over its
 * own mock's writes.
 */
export default function globalTeardown(): void {
  // Set by playwright.config.ts, which computes it (in this same process).
  const MOCK_WRITE_LOG = process.env.MOCK_WRITE_LOG ?? "";
  if (!MOCK_WRITE_LOG || !existsSync(MOCK_WRITE_LOG)) {
    // Locally, a mock adopted from an earlier start (`reuseExistingServer`)
    // was not started with the log, so there is nothing of this run's to check.
    console.warn(
      `[contract gate] no write log at ${MOCK_WRITE_LOG}: the mock was not started by this run, so its writes were not checked.`,
    );
    return;
  }
  const records = readFileSync(MOCK_WRITE_LOG, "utf8")
    .split("\n")
    .filter((line) => line.length > 0)
    .map((line) => JSON.parse(line) as WriteRecord);
  // One line per distinct problem, however many requests hit it.
  const problems = new Map<string, number>();
  for (const record of records) {
    for (const problem of writeProblems(record)) {
      problems.set(problem, (problems.get(problem) ?? 0) + 1);
    }
  }
  if (problems.size > 0) {
    const lines = [...problems].map(([problem, count]) => `  - ${problem} (${String(count)}×)`);
    throw new Error(
      [
        `[contract gate] the mock erserver answered ${String(problems.size)} kind(s) of write in a shape the API contract does not declare (src/lib/api/openapi.json):`,
        ...lines,
        "Fix the mock to answer as the server does: tests/support/contract-shape.ts says how this is checked.",
      ].join("\n"),
    );
  }
  console.log(
    `[contract gate] ${String(records.length)} write responses from the mock, each in the shape the API contract declares.`,
  );
}
