import { createHash } from "node:crypto";
import { tmpdir } from "node:os";
import { join } from "node:path";

/**
 * Where the functional tier's mock erserver logs the responses it sends to
 * writes, for the contract gate to check (#1354, `contract-shape.ts`).
 *
 * In the OS temp directory, not `test-results/`: Playwright empties that after
 * the mock has started, and the mock's next write would find no directory to
 * append to. Named after this checkout, so two worktrees on one machine
 * cannot read each other's writes. The config and the teardown both run with
 * the frontend directory as their working directory, so they agree.
 */
export const MOCK_WRITE_LOG = join(
  tmpdir(),
  `er-mock-writes-${createHash("sha1").update(process.cwd()).digest("hex").slice(0, 12)}.jsonl`,
);
