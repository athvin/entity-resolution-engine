/**
 * Apply the committed SQL migrations in ./drizzle to ERWEB_DATABASE_URL.
 * Deliberately tiny: drizzle-orm's migrator over postgres.js, nothing else.
 */
import { drizzle } from "drizzle-orm/postgres-js";
import { migrate } from "drizzle-orm/postgres-js/migrator";
import postgres from "postgres";
import { pathToFileURL } from "node:url";

/** @template T @param {() => Promise<T>} apply */
export async function migrateWithRetries(apply, { attempts = 3, delayMs = 100 } = {}) {
  for (let attempt = 1; attempt <= attempts; attempt += 1) {
    try {
      return await apply();
    } catch (error) {
      if (error?.code !== "55P03" || attempt === attempts) throw error;
      await new Promise((resolve) => setTimeout(resolve, delayMs));
    }
  }
  throw new Error("migration retry loop exited without a result");
}

async function main() {
  const url = process.env.ERWEB_DATABASE_URL;
  if (!url) {
    console.error("ERWEB_DATABASE_URL is required");
    process.exit(2);
  }

  const client = postgres(url, { max: 1, onnotice: () => {}, lock_timeout: 5 });
  try {
    await migrateWithRetries(() =>
      migrate(drizzle(client), {
        migrationsFolder: new URL("../drizzle", import.meta.url).pathname,
      }),
    );
    console.log("erweb migrations applied");
  } finally {
    await client.end();
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  await main();
}
