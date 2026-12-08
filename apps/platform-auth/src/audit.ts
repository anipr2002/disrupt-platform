/**
 * The platform's audit log, which this service shares with the server in PostgreSQL:
 * sign-ins are written here, every change to the catalogue by the server
 * (`crates/platform-catalogue`). The table and the trigger that refuses changes to it
 * are the server's own (`schema_postgres.rs`); they are made here too, the same, so that
 * whichever starts first makes them and a sign-in is never lost for want of the table.
 */
import type { Pool } from "pg";

export const AUDIT_LOG_SQL = `
CREATE TABLE IF NOT EXISTS audit_log (
    id BIGSERIAL PRIMARY KEY,
    at BIGINT NOT NULL,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    subject TEXT,
    detail TEXT
);
CREATE OR REPLACE FUNCTION audit_log_refuse() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'the audit log is never changed, and nothing is ever removed from it';
END $$;
CREATE OR REPLACE TRIGGER audit_log_never_changed BEFORE UPDATE OR DELETE ON audit_log
    FOR EACH ROW EXECUTE FUNCTION audit_log_refuse();
CREATE OR REPLACE TRIGGER audit_log_never_emptied BEFORE TRUNCATE ON audit_log
    FOR EACH STATEMENT EXECUTE FUNCTION audit_log_refuse();
`;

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
