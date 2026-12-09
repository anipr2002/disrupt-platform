/**
 * `POST /platform/token?organizationId=…`: a token for the platform's server, from a
 * session (a person, or a program signed in with a code) or an organisation's API key
 * (`x-api-key`). It names who (`sub`), the organisation (`org`) and the role there
 * (`role`), for the audience `disrupt-platform`, and lasts 15 minutes; the server checks
 * it against this service's published keys without asking it. The answer also says the
 * role, and who it is for (a person's email and name, or an API key's name), for the
 * app to show who it is signed in as without reading the token.
 */
import type { Pool } from "pg";
import type { Auth } from "./auth.ts";
import { type PlatformRole, platformRole } from "./roles.ts";

export const AUDIENCE = "disrupt-platform";
/** How long a token lasts, in seconds. */
export const TOKEN_LIFETIME = 15 * 60;

function refused(status: number, error: string): Response {
  return Response.json({ error }, { status });
}

/** Who a token is for, found from the request. */
interface Holder {
  sub: string;
  org: string;
  role: PlatformRole;
  /** A person's email; none for an API key. */
  email: string | null;
  /** A person's name, or an API key's. */
  name: string | null;
}

async function fromApiKey(
  auth: Auth,
  key: string,
  asked: string | null,
): Promise<Holder | Response> {
  const verified = await auth.api.verifyApiKey({ body: { key } });
  if (!verified.valid || !verified.key) {
    return refused(
      401,
      "the API key is not one this sign-in gave, or it was revoked",
    );
  }
  const org = verified.key.referenceId;
  if (asked !== null && asked !== org) {
    return refused(403, "the API key belongs to another organisation");
  }
  const metadata = (verified.key.metadata ?? {}) as { role?: unknown };
  const role =
    typeof metadata.role === "string" ? platformRole(metadata.role) : "member";
  if (role === null) {
    return refused(403, "the API key gives no role the platform knows");
  }
  return {
    sub: `apikey:${verified.key.id}`,
    org,
    role,
    email: null,
    name: verified.key.name ?? null,
  };
}

async function fromSession(
  auth: Auth,
  pool: Pool,
  headers: Headers,
  asked: string | null,
): Promise<Holder | Response> {
  const session = await auth.api.getSession({ headers });
  if (!session) {
    return refused(
      401,
      "sign in first: send a session's token as Authorization: Bearer",
    );
  }
  const org =
    asked ??
    (session.session as { activeOrganizationId?: string | null })
      .activeOrganizationId ??
    null;
  if (org === null) {
    return refused(400, "say which organisation, as ?organizationId=");
  }
  const member = await pool.query<{ role: string }>(
    'SELECT role FROM member WHERE "organizationId" = $1 AND "userId" = $2',
    [org, session.user.id],
  );
  const stored = member.rows[0]?.role;
  if (stored === undefined) {
    return refused(403, "you are not a member of that organisation");
  }
  const role = platformRole(stored);
  if (role === null) {
    return refused(403, "your role there gives no access to the platform");
  }
  return {
    sub: session.user.id,
    org,
    role,
    email: session.user.email,
    name: session.user.name || null,
  };
}

export async function platformToken(
  auth: Auth,
  pool: Pool,
  request: Request,
): Promise<Response> {
  if (request.method !== "POST") {
    return refused(405, "ask for a token with POST");
  }
  const asked = new URL(request.url).searchParams.get("organizationId");
  const key = request.headers.get("x-api-key");
  const holder =
    key !== null
      ? await fromApiKey(auth, key, asked)
      : await fromSession(auth, pool, request.headers, asked);
  if (holder instanceof Response) {
    return holder;
  }
  const now = Math.floor(Date.now() / 1000);
  const { email, name, ...claims } = holder;
  const { token } = await auth.api.signJWT({
    body: {
      payload: {
        ...claims,
        aud: AUDIENCE,
        iat: now,
        exp: now + TOKEN_LIFETIME,
      },
    },
  });
  return Response.json({
    token,
    expiresIn: TOKEN_LIFETIME,
    role: holder.role,
    email,
    name,
  });
}
