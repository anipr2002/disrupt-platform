/**
 * The platform's audit log, which this service shares with the server in PostgreSQL:
 * sign-ins are written here, every change to the catalogue by the server
 * (`crates/platform-catalogue`). The table and the trigger that refuses changes to it
 * are the server's own (`crates/platform-catalogue/src/schema.rs`); they are made here too, the same, so that
 * whichever starts first makes them and a sign-in is never lost for want of the table.
 */
import { readFileSync } from "node:fs";
import type { Pool } from "pg";

/** The log and its trigger, as the server's catalogue makes them (a Rust test checks). */
export const AUDIT_LOG_SQL = readFileSync(
  new URL("./audit-log.sql", import.meta.url),
  "utf8",
);

/** Makes the audit log if it is not there. */
export async function prepareAuditLog(pool: Pool): Promise<void> {
  // Two services starting at once may both make the function; one waits for the other.
  const client = await pool.connect();
  try {
    await client.query("SELECT pg_advisory_lock(4890)");
    await client.query(AUDIT_LOG_SQL);
  } finally {
    await client.query("SELECT pg_advisory_unlock(4890)").catch(() => {});
    client.release();
  }
}

/** Writes one entry: `actor` did `action` to `subject`. */
export async function audit(
  pool: Pool,
  actor: string,
  action: string,
  subject: string | null,
  detail: unknown = null,
): Promise<void> {
  const nanoseconds = BigInt(Date.now()) * 1_000_000n;
  await pool.query(
    "INSERT INTO audit_log (at, actor, action, subject, detail) VALUES ($1, $2, $3, $4, $5)",
    [
      nanoseconds.toString(),
      actor,
      action,
      subject,
      detail === null ? null : JSON.stringify(detail),
    ],
  );
}
