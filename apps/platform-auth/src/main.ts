/**
 * The sign-in service: Better Auth's routes under `/api/auth`, the platform's tokens at
 * `/platform/token`, the device page at `/device`, on the address `DISRUPT_AUTH_LISTEN`
 * (127.0.0.1:4894 unless given). Reads `DATABASE_URL`, `BETTER_AUTH_SECRET`,
 * `BETTER_AUTH_URL` (where people reach it), and for the first start
 * `DISRUPT_PLATFORM_ORGANIZATION`, `DISRUPT_AUTH_ORGANIZATION_NAME`,
 * `DISRUPT_AUTH_ADMIN_EMAIL` and `DISRUPT_AUTH_ADMIN_PASSWORD`.
 */
import { createServer } from "node:http";
import { getMigrations } from "better-auth/db/migration";
import pg from "pg";
import { prepareAuditLog } from "./audit.ts";
import { makeAuth } from "./auth.ts";
import { bootstrap } from "./bootstrap.ts";
import { serve } from "./serve.ts";

function needed(name: string): string {
  const value = process.env[name]?.trim();
  if (!value) {
    throw new Error(`the sign-in service needs ${name}`);
  }
  return value;
}

const listen = process.env.DISRUPT_AUTH_LISTEN?.trim() || "127.0.0.1:4894";
const split = listen.lastIndexOf(":");
const host = listen.slice(0, split).replace(/^\[|\]$/g, "");
const port = Number(listen.slice(split + 1));
const pool = new pg.Pool({ connectionString: needed("DATABASE_URL"), max: 8 });
const auth = makeAuth({
  pool,
  baseURL: needed("BETTER_AUTH_URL"),
  secret: needed("BETTER_AUTH_SECRET"),
});
const { runMigrations } = await getMigrations(auth.options);
await runMigrations();
await prepareAuditLog(pool);
const made = await bootstrap(auth, {
  organizationId: needed("DISRUPT_PLATFORM_ORGANIZATION"),
  organizationName:
    process.env.DISRUPT_AUTH_ORGANIZATION_NAME?.trim() || "Robots",
  email: needed("DISRUPT_AUTH_ADMIN_EMAIL"),
  password: needed("DISRUPT_AUTH_ADMIN_PASSWORD"),
});
for (const what of made) {
  console.log(`made ${what}`);
}
createServer(serve(auth, pool)).listen(port, host, () => {
  console.log(`sign-in listening on http://${listen}`);
});
