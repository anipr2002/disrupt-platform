/**
 * The sign-in service against a real PostgreSQL: the tokens it gives the platform's
 * server, to whom, and whom it refuses.
 */
import { getMigrations } from "better-auth/db/migration";
import { createLocalJWKSet, decodeJwt, jwtVerify } from "jose";
import pg from "pg";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { prepareAuditLog } from "../src/audit.ts";
import { type Auth, DEVICE_CLIENT_ID, makeAuth } from "../src/auth.ts";
import { bootstrap } from "../src/bootstrap.ts";
import { answer } from "../src/serve.ts";
import { AUDIENCE } from "../src/token.ts";
import { type Postgres, skip, startPostgres } from "./postgres.ts";

const BASE = "http://127.0.0.1:4894";
const ORG = "org_robots";
const ADMIN = { email: "ada@example.com", password: "correct horse battery" };

let postgres: Postgres;
let pool: pg.Pool;
let auth: Auth;

function ask(path: string, init: RequestInit = {}): Promise<Response> {
  return answer(auth, pool, new Request(`${BASE}${path}`, init));
}

function json(
  body: unknown,
  headers: Record<string, string> = {},
): RequestInit {
  return {
    method: "POST",
    headers: { "content-type": "application/json", origin: BASE, ...headers },
    body: JSON.stringify(body),
  };
}

async function sessionOf(email: string, password: string): Promise<string> {
  const signedIn = await ask(
    "/api/auth/sign-in/email",
    json({ email, password }),
  );
  expect(signedIn.status).toBe(200);
  return ((await signedIn.json()) as { token: string }).token;
}

async function tokenFor(init: RequestInit, org: string | null = ORG) {
  const query = org === null ? "" : `?organizationId=${org}`;
  return ask(`/platform/token${query}`, { method: "POST", ...init });
}

/** The claims of `token`, once checked against the keys the service publishes. */
async function verified(token: string) {
  const keys = await (await ask("/api/auth/jwks")).json();
  const { payload } = await jwtVerify(token, createLocalJWKSet(keys), {
    audience: AUDIENCE,
    issuer: BASE,
  });
  return payload;
}

async function addMember(email: string, role: string): Promise<string> {
  const context = await auth.$context;
  const user = await context.internalAdapter.createUser(
    { email, name: email, emailVerified: true },
    { method: "email-password" },
  );
  await context.internalAdapter.linkAccount({
    userId: user.id,
    providerId: "credential",
    accountId: user.id,
    password: await context.password.hash("member password"),
  });
  if (role !== "none") {
    await context.adapter.create({
      model: "member",
      data: {
        organizationId: ORG,
        userId: user.id,
        role,
        createdAt: new Date(),
      },
    });
  }
  return user.id;
}

describe.skipIf(skip)("the sign-in service", () => {
  beforeAll(async () => {
    postgres = await startPostgres();
    pool = new pg.Pool({ connectionString: postgres.url, max: 4 });
    auth = makeAuth({
      pool,
      baseURL: BASE,
      secret: "a test secret of at least 32 characters",
      pollInterval: "1s",
    });
    await (await getMigrations(auth.options)).runMigrations();
    await prepareAuditLog(pool);
    await bootstrap(auth, {
      organizationId: ORG,
      organizationName: "Robots",
      ...ADMIN,
    });
  }, 120_000);

  afterAll(async () => {
    await pool?.end();
    postgres?.stop();
  });

  it("should give a person signed in a token naming them, the organisation and their role", async () => {
    const session = await sessionOf(ADMIN.email, ADMIN.password);

    const answered = await tokenFor({
      headers: { authorization: `Bearer ${session}` },
    });

    expect(answered.status).toBe(200);
    const { token, ...said } = (await answered.json()) as Record<
      string,
      unknown
    > & { token: string };
    const claims = await verified(token);
    expect(claims.org).toBe(ORG);
    expect(claims.role).toBe("admin");
    expect(claims.aud).toBe(AUDIENCE);
    expect(Number(claims.exp) - Number(claims.iat)).toBe(900);
    // Who it is for is said beside the token, for the app to show; not in it.
    expect(said).toEqual({
      expiresIn: 900,
      role: "admin",
      email: ADMIN.email,
      name: expect.any(String),
    });
    expect(claims.email).toBeUndefined();
  });

  it("should give no token for a session once it is signed out of", async () => {
    const session = await sessionOf(ADMIN.email, ADMIN.password);
    const bearer = { authorization: `Bearer ${session}` };

    const out = await ask("/api/auth/sign-out", json({}, bearer));
    const after = await tokenFor({ headers: bearer });

    expect(out.status).toBe(200);
    expect(after.status).toBe(401);
  });

  it("should refuse a token to anyone not signed in", async () => {
    const answered = await tokenFor({});

    expect(answered.status).toBe(401);
  });

  it("should refuse a token for an organisation the person is not in", async () => {
    await addMember("eve@example.com", "none");
    const session = await sessionOf("eve@example.com", "member password");

    const answered = await tokenFor({
      headers: { authorization: `Bearer ${session}` },
    });

    expect(answered.status).toBe(403);
  });

  it("should give a viewer a token with the role viewer", async () => {
    await addMember("vic@example.com", "viewer");
    const session = await sessionOf("vic@example.com", "member password");

    const answered = await tokenFor({
      headers: { authorization: `Bearer ${session}` },
    });

    const { token } = (await answered.json()) as { token: string };
    expect(decodeJwt(token).role).toBe("viewer");
  });

  it("should keep sign-up closed", async () => {
    const answered = await ask(
      "/api/auth/sign-up/email",
      json({
        email: "mallory@example.com",
        password: "a long password",
        name: "m",
      }),
    );

    expect(answered.status).toBeGreaterThanOrEqual(400);
    const context = await auth.$context;
    expect(
      await context.internalAdapter.findUserByEmail("mallory@example.com"),
    ).toBeNull();
  });

  it("should give the plugin's own tokens an audience the server does not take", async () => {
    const session = await sessionOf(ADMIN.email, ADMIN.password);

    const answered = await ask("/api/auth/token", {
      headers: { authorization: `Bearer ${session}` },
    });

    const { token } = (await answered.json()) as { token: string };
    expect(decodeJwt(token).aud).not.toBe(AUDIENCE);
  });

  it("should let a program on another device in once someone types its code and signs in", async () => {
    const code = await ask(
      "/api/auth/device/code",
      json({ client_id: DEVICE_CLIENT_ID }),
    );
    const { device_code, user_code, verification_uri } =
      (await code.json()) as Record<string, string>;
    expect(verification_uri).toBe(`${BASE}/device`);
    const poll = () =>
      ask(
        "/api/auth/device/token",
        json({
          grant_type: "urn:ietf:params:oauth:grant-type:device_code",
          device_code,
          client_id: DEVICE_CLIENT_ID,
        }),
      );
    expect((await poll()).status).toBe(400);

    const page = await ask("/device", {
      method: "POST",
      headers: { "content-type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({ user_code, ...ADMIN }).toString(),
    });

    expect(page.status).toBe(200);
    expect(await page.text()).toContain("Signed in");
    // RFC 8628: a program polling faster than it was told is told to slow down.
    await new Promise((r) => setTimeout(r, 1_100));
    const polled = await poll();
    expect(polled.status).toBe(200);
    const { access_token } = (await polled.json()) as { access_token: string };
    const answered = await tokenFor({
      headers: { authorization: `Bearer ${access_token}` },
    });
    expect(answered.status).toBe(200);
  });

  it("should not let a program in when the password is wrong", async () => {
    const code = await ask(
      "/api/auth/device/code",
      json({ client_id: DEVICE_CLIENT_ID }),
    );
    const { user_code } = (await code.json()) as Record<string, string>;

    const page = await ask("/device", {
      method: "POST",
      headers: { "content-type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        user_code,
        email: ADMIN.email,
        password: "wrong",
      }).toString(),
    });

    expect(page.status).toBe(400);
    expect(await page.text()).toContain("do not match");
  });

  it("should give an organisation's API key a token, and none once it is deleted", async () => {
    const session = await sessionOf(ADMIN.email, ADMIN.password);
    const bearer = { authorization: `Bearer ${session}` };
    const made = await ask(
      "/api/auth/api-key/create",
      json(
        { organizationId: ORG, name: "rover-1", metadata: { role: "member" } },
        bearer,
      ),
    );
    expect(made.status).toBe(200);
    const { key, id } = (await made.json()) as { key: string; id: string };

    const answered = await tokenFor({ headers: { "x-api-key": key } }, null);

    expect(answered.status).toBe(200);
    const { token, ...said } = (await answered.json()) as Record<
      string,
      unknown
    > & { token: string };
    const claims = decodeJwt(token);
    expect(claims).toMatchObject({
      sub: `apikey:${id}`,
      org: ORG,
      role: "member",
    });
    expect(said).toEqual({
      expiresIn: 900,
      role: "member",
      email: null,
      name: "rover-1",
    });

    const deleted = await ask(
      "/api/auth/api-key/delete",
      json({ keyId: id }, bearer),
    );
    expect(deleted.status).toBe(200);
    const after = await tokenFor({ headers: { "x-api-key": key } }, null);
    expect(after.status).toBe(401);
  });

  it("should not let a member make API keys", async () => {
    await addMember("mo@example.com", "member");
    const session = await sessionOf("mo@example.com", "member password");

    const made = await ask(
      "/api/auth/api-key/create",
      json(
        { organizationId: ORG, name: "sneaky" },
        { authorization: `Bearer ${session}` },
      ),
    );

    expect(made.status).toBe(403);
  });

  it("should write each sign-in to an audit log that refuses to be changed", async () => {
    const before = await pool.query(
      "SELECT count(*)::int AS n FROM audit_log WHERE action = 'sign-in'",
    );
    await sessionOf(ADMIN.email, ADMIN.password);

    const after = await pool.query(
      "SELECT count(*)::int AS n FROM audit_log WHERE action = 'sign-in'",
    );

    expect(after.rows[0].n).toBe(before.rows[0].n + 1);
    await expect(
      pool.query("UPDATE audit_log SET actor = 'eve'"),
    ).rejects.toThrow(/never changed/);
    await expect(pool.query("DELETE FROM audit_log")).rejects.toThrow(
      /never changed/,
    );
    await expect(pool.query("TRUNCATE audit_log")).rejects.toThrow(
      /never changed/,
    );
  });
});
