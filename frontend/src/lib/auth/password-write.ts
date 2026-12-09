import "server-only";
import { sql } from "drizzle-orm";

import type { Db } from "@/lib/db";

/** Both release colours take this lock before issuing a password session or
 * invalidating credentials. Recheck the credential inside the transaction. */
export async function passwordWrite<T>(
  database: Db,
  userId: string,
  write: (tx: Db) => Promise<T>,
): Promise<T> {
  return database.transaction(async (tx) => {
    await tx.execute(
      sql`SELECT pg_advisory_xact_lock(hashtext('erweb.password'), hashtext(${userId}))`,
    );
    return write(tx);
  });
}
