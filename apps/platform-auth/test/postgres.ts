/**
 * A PostgreSQL of its own in Docker for a test file, small and removed when it ends;
 * `DISRUPT_SKIP_POSTGRES` skips the tests that need one.
 */
import { execFileSync } from "node:child_process";
import pg from "pg";

export const skip = Boolean(process.env.DISRUPT_SKIP_POSTGRES);

export interface Postgres {
  url: string;
  stop(): void;
}

function docker(...args: string[]): string {
  return execFileSync("docker", args, { encoding: "utf8" }).trim();
}

export async function startPostgres(): Promise<Postgres> {
  const id = docker(
    "run",
    "--detach",
    "--rm",
    "--memory",
    "256m",
    "--label",
    "disrupt.test=platform-postgres",
    "--publish",
    "127.0.0.1::5432",
    "--env",
    "POSTGRES_PASSWORD=disrupt-test",
    "--env",
    "POSTGRES_DB=platform",
    "postgres:16",
    "-c",
    "fsync=off",
  );
  const stop = () => {
    try {
      docker("rm", "--force", id);
    } catch {}
  };
  try {
    const port = docker("port", id, "5432/tcp").split("\n")[0].split(":").pop();
    const url = `postgres://postgres:disrupt-test@127.0.0.1:${port}/platform`;
    const until = Date.now() + 60_000;
    for (;;) {
      const client = new pg.Client({ connectionString: url });
      try {
        await client.connect();
        await client.query("SELECT 1");
        await client.end();
        break;
      } catch (error) {
        await client.end().catch(() => {});
        if (Date.now() > until) throw error;
        await new Promise((r) => setTimeout(r, 250));
      }
    }
    return { url, stop };
  } catch (error) {
    stop();
    throw error;
  }
}
