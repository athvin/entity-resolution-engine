import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

/**
 * The committed drizzle migrations, cut off after `lastTag` — so a test can
 * stand up a database exactly as an earlier release left it, write rows the way
 * that release did, and then run the REAL remaining migrations over them. That
 * is the only way to test a backfill or a constraint change against existing
 * data rather than against an empty table.
 *
 * Drizzle's migrator reads `meta/_journal.json` and the SQL files it names, and
 * on a later run applies every journal entry newer than the last one recorded —
 * so migrating the full folder afterwards picks up exactly where this stopped.
 */
// Resolved from the working directory, exactly as `src/lib/db/index.ts` does:
// both test tiers run from `frontend/`, and under jsdom `import.meta.url` is
// not a file URL.
const MIGRATIONS = path.resolve(process.cwd(), "drizzle");

interface Journal {
  entries: { tag: string }[];
}

export function migrationsThrough(lastTag: string): string {
  const journal = JSON.parse(
    readFileSync(path.join(MIGRATIONS, "meta/_journal.json"), "utf8"),
  ) as Journal;
  const cut = journal.entries.findIndex((entry) => entry.tag === lastTag);
  if (cut < 0) throw new Error(`no migration tagged ${lastTag}`);
  const kept = journal.entries.slice(0, cut + 1);

  const folder = mkdtempSync(path.join(tmpdir(), "erweb-migrations-"));
  mkdirSync(path.join(folder, "meta"));
  for (const entry of kept) {
    copyFileSync(path.join(MIGRATIONS, `${entry.tag}.sql`), path.join(folder, `${entry.tag}.sql`));
  }
  writeFileSync(
    path.join(folder, "meta/_journal.json"),
    JSON.stringify({ ...journal, entries: kept }),
  );
  return folder;
}

/** The full committed migrations folder. */
export const ALL_MIGRATIONS = MIGRATIONS;
