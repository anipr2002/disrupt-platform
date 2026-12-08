/** Routes a request from Node's server to Better Auth, the token endpoint or the page. */
import type { IncomingMessage, ServerResponse } from "node:http";
import type { Pool } from "pg";
import type { Auth } from "./auth.ts";
import { devicePage } from "./pages.ts";
import { platformToken } from "./token.ts";

/** At most this much of a request's body is read. */
const MOST_BODY = 64 * 1024;

async function toRequest(
  incoming: IncomingMessage,
  origin: string,
): Promise<Request> {
  const headers = new Headers();
  for (const [name, value] of Object.entries(incoming.headers)) {
    if (Array.isArray(value)) {
      for (const v of value) headers.append(name, v);
    } else if (value !== undefined) {
      headers.set(name, value);
    }
  }
  const method = incoming.method ?? "GET";
  let body: Uint8Array<ArrayBuffer> | undefined;
  if (method !== "GET" && method !== "HEAD") {
    const parts: Buffer[] = [];
    let size = 0;
    for await (const part of incoming) {
      size += (part as Buffer).length;
      if (size > MOST_BODY) {
        throw new Error("too large");
      }
      parts.push(part as Buffer);
    }
    body = new Uint8Array(Buffer.concat(parts));
  }
  return new Request(new URL(incoming.url ?? "/", origin), {
    method,
    headers,
    body,
  });
}

/** Answers `request`, wherever it came from. */
export async function answer(
  auth: Auth,
  pool: Pool,
  request: Request,
): Promise<Response> {
  const path = new URL(request.url).pathname;
  if (path.startsWith("/api/auth/")) {
    return auth.handler(request);
  }
  if (path === "/platform/token") {
    return platformToken(auth, pool, request);
  }
  if (path === "/device") {
    return devicePage(auth, request);
  }
  if (path === "/healthz") {
    return new Response("ok");
  }
  return Response.json(
    { error: `there is nothing at ${path}` },
    { status: 404 },
  );
}

export function serve(auth: Auth, pool: Pool) {
  const origin = new URL(auth.options.baseURL ?? "http://127.0.0.1").origin;
  return async (incoming: IncomingMessage, outgoing: ServerResponse) => {
    let response: Response;
    try {
      response = await answer(auth, pool, await toRequest(incoming, origin));
    } catch (error) {
      console.error(error);
      response = Response.json(
        { error: "the sign-in service failed" },
        { status: 500 },
      );
    }
    outgoing.writeHead(response.status, Object.fromEntries(response.headers));
    outgoing.end(Buffer.from(await response.arrayBuffer()));
  };
}
