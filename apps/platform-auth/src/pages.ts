/**
 * The one page people see: where a code shown by a program on another device (the app,
 * signing in to a platform) is typed, with the person's email and password, to let that
 * program in. Plain HTML with no script, so it works under any policy and every browser.
 */
import type { Auth } from "./auth.ts";

const STYLE = `
  body { font: 15px/1.5 Inter, system-ui, sans-serif; color: #111; background: #fff;
    max-width: 22rem; margin: 15vh auto; padding: 0 16px; letter-spacing: -0.01em; }
  h1 { font-size: 20px; letter-spacing: -0.03em; margin: 0 0 4px; }
  p { color: #666; margin: 0 0 24px; }
  label { display: block; color: #666; font-size: 13px; margin: 16px 0 4px; }
  input { width: 100%; box-sizing: border-box; font: inherit; padding: 8px 12px;
    border: 1px solid #ddd; border-radius: 999px; }
  input:focus { outline: 2px solid #4f46e5; outline-offset: 1px; }
  button { margin-top: 24px; width: 100%; font: inherit; padding: 8px 12px; border: 0;
    border-radius: 999px; background: #111; color: #fff; cursor: pointer; }
  button:active { transform: scale(0.98); }
  .refused { color: #b91c1c; }
  @media (prefers-color-scheme: dark) {
    body { background: #0b0b0c; color: #eee; } p, label { color: #999; }
    input { background: #161618; color: #eee; border-color: #333; }
    button { background: #eee; color: #111; }
  }`;

function html(text: string): string {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

function page(title: string, body: string, status = 200): Response {
  return new Response(
    `<!doctype html><html lang="en"><head><meta charset="utf-8">` +
      `<meta name="viewport" content="width=device-width, initial-scale=1">` +
      `<title>${html(title)}</title><style>${STYLE}</style></head><body>${body}</body></html>`,
    {
      status,
      headers: {
        "content-type": "text/html; charset=utf-8",
        "content-security-policy":
          "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'",
        "x-frame-options": "DENY",
        "cache-control": "no-store",
      },
    },
  );
}

function form(code: string, refusal?: string): Response {
  return page(
    "Sign in a device",
    `<h1>Sign in a device</h1>
<p>Type the code the app shows, and sign in to let it read and upload recordings as you.</p>
${refusal ? `<p class="refused">${html(refusal)}</p>` : ""}
<form method="post" action="/device">
<label for="code">Code</label>
<input id="code" name="user_code" value="${html(code)}" autocomplete="off" autocapitalize="characters" required>
<label for="email">Email</label>
<input id="email" name="email" type="email" autocomplete="username" required>
<label for="password">Password</label>
<input id="password" name="password" type="password" autocomplete="current-password" required>
<button type="submit">Sign in</button>
</form>`,
    refusal ? 400 : 200,
  );
}

/** Answers `GET` and `POST /device`. */
export async function devicePage(
  auth: Auth,
  request: Request,
): Promise<Response> {
  const url = new URL(request.url);
  if (request.method === "GET") {
    return form(url.searchParams.get("user_code") ?? "");
  }
  if (request.method !== "POST") {
    return page("Not allowed", "<h1>Not allowed</h1>", 405);
  }
  const fields = new URLSearchParams(await request.text());
  const code = (fields.get("user_code") ?? "")
    .trim()
    .toUpperCase()
    .replace(/-/g, "");
  const email = fields.get("email") ?? "";
  const password = fields.get("password") ?? "";
  let token: string;
  try {
    const signedIn = await auth.api.signInEmail({ body: { email, password } });
    token = signedIn.token;
  } catch {
    return form(code, "That email and password do not match.");
  }
  const signedIn = new Headers({ authorization: `Bearer ${token}` });
  try {
    // The code is claimed for the person first, then let in: Better Auth lets in only
    // a code claimed by whoever approves it.
    await auth.api.deviceVerify({
      query: { user_code: code },
      headers: signedIn,
    });
    await auth.api.deviceApprove({
      body: { userCode: code },
      headers: signedIn,
    });
  } catch {
    return form(
      code,
      "That code is not waiting to sign in. Ask the app for a new one.",
    );
  }
  return page(
    "Signed in",
    "<h1>Signed in</h1><p>Go back to the app. You can close this page.</p>",
  );
}
