import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";

import {
  contractExemption,
  findBreakingMigrations,
  nullabilityOffenders,
  stripNoise,
} from "../../scripts/check-migrations.mjs";
import { migrateWithRetries } from "../../scripts/db-migrate.mjs";

/**
 * The gate in `scripts/check-migrations.mjs` asserts that every committed
 * drizzle migration can be applied while the PREVIOUS release is still
 * serving — which is not a hypothetical property but the literal deployment
 * order: `templates/job-db-migrate.yaml` is a `helm.sh/hook: pre-upgrade`, so
 * Helm applies it and waits before it touches the Deployment.
 *
 * Every case here plants a violation and requires the gate to report it. The
 * reason that discipline is non-negotiable in this repo is written out in
 * `bff-authz-gate.test.ts`: the first version of that invariant was a semgrep
 * rule whose pattern failed to parse, and semgrep reported it as run with zero
 * findings — a silent false green over the property it existed to protect.
 */

let dir: string | null = null;

function migrations(files: Record<string, string>): string {
  dir = mkdtempSync(path.join(tmpdir(), "migration-gate-"));
  for (const [name, sql] of Object.entries(files)) {
    writeFileSync(path.join(dir, name), sql);
  }
  return dir;
}

afterEach(() => {
  if (dir) rmSync(dir, { recursive: true, force: true });
  dir = null;
});

describe("hard breaks are refused", () => {
  it.each([
    ["DROP COLUMN", `ALTER TABLE "erweb"."users" DROP COLUMN "email";`],
    ["DROP TABLE", `DROP TABLE "erweb"."sessions";`],
    ["DROP SCHEMA", `DROP SCHEMA "erweb" CASCADE;`],
    ["RENAME", `ALTER TABLE "erweb"."users" RENAME COLUMN "email" TO "address";`],
    ["ALTER COLUMN … TYPE", `ALTER TABLE "erweb"."users" ALTER COLUMN "id" SET DATA TYPE bigint;`],
    ["SET NOT NULL", `ALTER TABLE "erweb"."users" ALTER COLUMN "org" SET NOT NULL;`],
  ])("%s", (_label, sql) => {
    const { findings, examined } = findBreakingMigrations(migrations({ "0001_x.sql": sql }));
    expect(examined).toBe(1);
    expect(findings).toHaveLength(1);
  });

  it("refuses ADD COLUMN NOT NULL with no DEFAULT", () => {
    // The old pod's INSERT does not name the new column, so it fails.
    const { findings } = findBreakingMigrations(
      migrations({ "0001_x.sql": `ALTER TABLE "erweb"."users" ADD COLUMN "org" text NOT NULL;` }),
    );
    expect(findings).toHaveLength(1);
    expect(findings[0]?.what).toContain("NOT NULL with no DEFAULT");
  });

  it("ALLOWS ADD COLUMN NOT NULL with a DEFAULT", () => {
    // The default is what keeps the old pod's existing INSERTs working — the
    // same line er_entity_diff's Severity draws between Safe and Breaking.
    const { findings } = findBreakingMigrations(
      migrations({
        "0001_x.sql": `ALTER TABLE "erweb"."users" ADD COLUMN "org" text DEFAULT 'default' NOT NULL;`,
      }),
    );
    expect(findings).toHaveLength(0);
  });

  it("allows a plain nullable ADD COLUMN", () => {
    const { findings } = findBreakingMigrations(
      migrations({ "0001_x.sql": `ALTER TABLE "erweb"."users" ADD COLUMN "note" text;` }),
    );
    expect(findings).toHaveLength(0);
  });
});

describe("invariant swaps require the same object", () => {
  it("allows a DROP INDEX replaced under the same name without blocking writes", () => {
    const { findings } = findBreakingMigrations(
      migrations({
        "0007_x.sql": `DROP INDEX "erweb"."segments_org_idx";
CREATE INDEX CONCURRENTLY "segments_org_idx" ON "erweb"."segments" USING btree ("org","dataset");`,
      }),
    );
    expect(findings).toHaveLength(0);
  });

  it("refuses a DROP INDEX that replaces nothing", () => {
    // An invariant given up permanently and silently.
    const { findings } = findBreakingMigrations(
      migrations({ "0001_x.sql": `DROP INDEX "erweb"."segments_org_idx";` }),
    );
    expect(findings).toHaveLength(1);
    expect(findings[0]?.what).toContain("no same-object replacement");
  });

  it("allows a DROP CONSTRAINT that is replaced, refuses one that is not", () => {
    const replaced = findBreakingMigrations(
      migrations({
        "0001_x.sql": `ALTER TABLE "erweb"."r" DROP CONSTRAINT "r_pk";
ALTER TABLE "erweb"."r" ADD CONSTRAINT "r_pk" PRIMARY KEY("org","dataset");`,
      }),
    );
    expect(replaced.findings).toHaveLength(0);

    const bare = findBreakingMigrations(
      migrations({ "0002_x.sql": `ALTER TABLE "erweb"."r" DROP CONSTRAINT "r_pk";` }),
    );
    expect(bare.findings).toHaveLength(1);
  });
});

describe("blue/green migration guards", () => {
  it("refuses a differently named index replacement", () => {
    const { findings } = findBreakingMigrations(
      migrations({
        "0001_x.sql": `DROP INDEX "erweb"."segments_org_idx";
CREATE INDEX CONCURRENTLY "segments_org_ds_idx" ON "erweb"."segments" USING btree ("org","dataset");`,
      }),
    );
    expect(findings).toHaveLength(1);
    expect(findings[0]?.what).toContain("segments_org_idx");
  });

  it("does not match the same index name in another schema", () => {
    const { findings } = findBreakingMigrations(
      migrations({
        "0001_x.sql": `DROP INDEX "erweb"."segments_org_idx";
CREATE INDEX CONCURRENTLY "segments_org_idx" ON "other"."segments" USING btree ("org","dataset");`,
      }),
    );
    expect(findings).toHaveLength(1);
    expect(findings[0]?.what).toContain("erweb.segments_org_idx");
  });

  it("does not let an unrelated constraint replacement excuse a drop", () => {
    const { findings } = findBreakingMigrations(
      migrations({
        "0001_x.sql": `ALTER TABLE "erweb"."r" DROP CONSTRAINT "r_pk";
ALTER TABLE "erweb"."r" ADD CONSTRAINT "r_pk2" PRIMARY KEY("org","dataset");`,
      }),
    );
    expect(findings).toHaveLength(1);
    expect(findings[0]?.what).toContain("r_pk");
  });

  it("refuses a blocking index build on an existing table", () => {
    const { findings } = findBreakingMigrations(
      migrations({
        "0001_x.sql": `CREATE INDEX "audit_session_idx" ON "erweb"."audit" USING btree ("session_id");`,
      }),
    );
    expect(findings).toHaveLength(1);
    expect(findings[0]?.what).toContain("CONCURRENTLY");
  });

  it("allows a plain index created with its table and a concurrent index on an existing table", () => {
    const { findings } = findBreakingMigrations(
      migrations({
        "0001_x.sql": `CREATE TABLE "erweb"."events" ("id" text PRIMARY KEY);
CREATE INDEX "events_id_idx" ON "erweb"."events" USING btree ("id");
CREATE INDEX CONCURRENTLY "audit_session_idx" ON "erweb"."audit" USING btree ("session_id");`,
      }),
    );
    expect(findings).toHaveLength(0);
  });

  it("scopes historical exemptions to exact filenames without editing shipped SQL", () => {
    for (const name of [
      "0007_thick_cyclops.sql",
      "0008_dark_hemingway.sql",
      "0011_slim_santa_claus.sql",
    ]) {
      const historical = readFileSync(path.resolve("drizzle", name), "utf8");
      expect(historical).not.toContain("er-contract:");
      expect(findBreakingMigrations(migrations({ [name]: historical })).findings).toHaveLength(0);

      const renamed = findBreakingMigrations(migrations({ [`9999_${name}`]: historical }));
      expect(renamed.findings.length).toBeGreaterThan(0);
      if (name.startsWith("0007_")) {
        expect(
          renamed.findings.some((finding) =>
            finding.what.includes("review_recommendations_org_review_id_pk"),
          ),
        ).toBe(true);
        expect(renamed.findings.some((finding) => finding.what.includes("CONCURRENTLY"))).toBe(
          true,
        );
      }
    }
  });
});

describe("the contract escape hatch", () => {
  const DROP = `ALTER TABLE "erweb"."users" DROP COLUMN "legacy";`;

  it("exempts a drop whose marker carries a real justification", () => {
    const { findings } = findBreakingMigrations(
      migrations({
        "0009_x.sql": `-- er-contract: release N+1 of the legacy-column removal; no reader
-- has named "legacy" since commit abc1234, which shipped two releases ago.
${DROP}`,
      }),
    );
    expect(findings).toHaveLength(0);
  });

  it("refuses a bare marker with no reason", () => {
    // An escape hatch nobody has to justify is just an absent gate.
    const { findings } = findBreakingMigrations(
      migrations({ "0009_x.sql": `-- er-contract:\n${DROP}` }),
    );
    expect(findings).toHaveLength(1);
    expect(findings[0]?.detail).toBe("marker has no reason");
  });

  it("refuses a marker whose reason is too short to say anything", () => {
    const { findings } = findBreakingMigrations(
      migrations({ "0009_x.sql": `-- er-contract: needed\n${DROP}` }),
    );
    expect(findings).toHaveLength(1);
  });

  it("reports the absence of a marker distinctly from an empty one", () => {
    const { findings } = findBreakingMigrations(migrations({ "0009_x.sql": DROP }));
    expect(findings[0]?.detail).toBe("no contract marker");
  });
});

describe("comments and literals cannot trigger the gate", () => {
  it("ignores a breaking statement quoted in a comment", () => {
    // This file's own header quotes `DROP COLUMN` while explaining it, which is
    // the exact mistake bff-envelope-contract.test.ts records making in its
    // first draft: a comment describing a bug read as the bug.
    const { findings } = findBreakingMigrations(
      migrations({
        "0001_x.sql": `-- supersedes the old DROP COLUMN approach
ALTER TABLE "erweb"."users" ADD COLUMN "note" text;`,
      }),
    );
    expect(findings).toHaveLength(0);
  });

  it("ignores a breaking phrase inside a string literal", () => {
    const { findings } = findBreakingMigrations(
      migrations({
        "0001_x.sql": `ALTER TABLE "erweb"."u" ADD COLUMN "s" text DEFAULT 'DROP TABLE x' NOT NULL;`,
      }),
    );
    expect(findings).toHaveLength(0);
  });

  it("strips line comments and literals but keeps the code", () => {
    const stripped = stripNoise(
      `SELECT 1; -- DROP TABLE t\nINSERT INTO u VALUES ('DROP TABLE v');`,
    );
    expect(stripped).not.toContain("DROP TABLE t");
    expect(stripped).not.toContain("DROP TABLE v");
    expect(stripped).toContain("SELECT 1");
    expect(stripped).toContain("INSERT INTO u");
  });

  it("does not end a literal on an escaped quote", () => {
    // `'it''s'` is one literal. Ending it early would expose its tail as code.
    expect(stripNoise(`VALUES ('it''s DROP TABLE t');`)).not.toContain("DROP TABLE");
  });
});

describe("the gate cannot pass by examining nothing", () => {
  it("reports zero examined files for an empty directory", () => {
    // main() turns this into exit 2 rather than success — the rename-detection
    // property. Asserted here because the directory moving is the realistic
    // way a gate stops covering anything.
    const { examined, findings } = findBreakingMigrations(migrations({}));
    expect(examined).toBe(0);
    expect(findings).toHaveLength(0);
  });

  it("ignores non-sql files so a stray artifact cannot inflate the count", () => {
    const { examined } = findBreakingMigrations(
      migrations({ "0001_x.sql": "SELECT 1;", "README.md": "DROP TABLE everything;" }),
    );
    expect(examined).toBe(1);
  });
});

describe("the helpers behave on their own", () => {
  it("scopes nullability to the clause, not the statement", () => {
    // `ADD COLUMN a NOT NULL, ADD COLUMN b DEFAULT 1` must not be excused by
    // b's default.
    const offenders = nullabilityOffenders(
      `ALTER TABLE t ADD COLUMN a text NOT NULL, ADD COLUMN b text DEFAULT 'x' NOT NULL;`,
    );
    expect(offenders).toHaveLength(1);
    expect(offenders[0]).toContain('"a"'.replace(/"/g, "") || "a");
  });

  it("allows a generated column to be NOT NULL without a default", () => {
    expect(
      nullabilityOffenders(
        `ALTER TABLE t ADD COLUMN n int GENERATED ALWAYS AS (1) STORED NOT NULL`,
      ),
    ).toHaveLength(0);
  });

  it("reads a multi-line marker reason", () => {
    const { exempt, reason } = contractExemption(
      `-- er-contract: the first line\n-- and the second line, together long enough\nDROP TABLE t;`,
    );
    expect(exempt).toBe(true);
    expect(reason).toContain("the second line");
  });
});

describe("migration lock retries", () => {
  it("retries lock_timeout failures and returns the eventual result", async () => {
    let calls = 0;
    const result = await migrateWithRetries(
      () => {
        calls += 1;
        if (calls < 3) {
          return Promise.reject(Object.assign(new Error("lock timeout"), { code: "55P03" }));
        }
        return Promise.resolve("applied");
      },
      { delayMs: 0 },
    );
    expect(result).toBe("applied");
    expect(calls).toBe(3);
  });

  it("does not retry a non-lock failure", async () => {
    let calls = 0;
    await expect(
      migrateWithRetries(
        () => {
          calls += 1;
          return Promise.reject(Object.assign(new Error("relation missing"), { code: "42P01" }));
        },
        { delayMs: 0 },
      ),
    ).rejects.toThrow("relation missing");
    expect(calls).toBe(1);
  });

  it("stops after the bounded number of lock timeout attempts", async () => {
    let calls = 0;
    await expect(
      migrateWithRetries(
        () => {
          calls += 1;
          return Promise.reject(Object.assign(new Error("lock timeout"), { code: "55P03" }));
        },
        { attempts: 3, delayMs: 0 },
      ),
    ).rejects.toThrow("lock timeout");
    expect(calls).toBe(3);
  });
});
