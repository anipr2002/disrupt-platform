import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { freePort, PAGE, recording } from "./live-helpers";

/**
 * Recordings kept by a data platform server, listed and opened from the home screen: a
 * `disrupt-platform` server the spec builds and starts itself, on a free port of this
 * computer's loopback with a folder of its own, and recordings uploaded to it with the
 * program's own `upload` (copies of `e2e/fixtures/make_recording.py`'s, under names of
 * each test's own, so each opens on a dashboard of its own). A second server, under
 * sign-in, runs beside the real sign-in service (`apps/platform-auth`) and a PostgreSQL
 * of its own in Docker, removed when the tests end.
 */

const ROOT = path.resolve(__dirname, "../../..");
const PROGRAM = path.join(ROOT, "target", "debug", "disrupt-platform");

let server: ChildProcess | null = null;
let serverUrl = "";
let data = "";

test.beforeAll(async () => {
  test.setTimeout(600_000);
  execFileSync(
    "cargo",
    ["build", "-p", "disrupt-platform-server", "--bin", "disrupt-platform"],
    { cwd: ROOT, stdio: "inherit" },
  );
  data = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-platform-"));
  const child = spawn(
    PROGRAM,
    ["serve", "--listen", "127.0.0.1:0", "--data", data],
    { stdio: ["ignore", "pipe", "inherit"] },
  );
  server = child;
  serverUrl = await new Promise<string>((resolve, reject) => {
    let said = "";
    child.stdout?.on("data", (chunk: Buffer) => {
      said += chunk.toString();
      const found = /listening on (http:\/\/\S+)/.exec(said);
      if (found?.[1]) resolve(found[1]);
    });
    child.once("exit", (code) =>
      reject(new Error(`the platform server ended (${code}): ${said}`)),
    );
  });
});

test.afterAll(() => {
  server?.kill();
  server = null;
  if (data) rmSync(data, { recursive: true, force: true });
});

/**
 * Uploads a copy of the recording called `name` as `device`'s, to `to` (the server
 * without sign-in unless given) with `apiKey` when given; answers its ID.
 */
function upload(
  name: string,
  device: string,
  to = serverUrl,
  apiKey?: string,
): string {
  const said = execFileSync(
    PROGRAM,
    ["upload", recording(name), "--server", to, "--device", device],
    {
      encoding: "utf8",
      env: apiKey
        ? { ...process.env, DISRUPT_PLATFORM_API_KEY: apiKey }
        : process.env,
    },
  );
  return said.split("\t")[0] ?? "";
}

/** The home screen's recording form, offering a server's recordings at `url`. */
async function listServer(page: Page, url: string) {
  await page.goto(PAGE);
  await page.getByTestId("source-kind-files").click();
  await page.getByTestId("recording-from-server").click();
  await page.getByTestId("server-address").fill(url);
  await page.getByTestId("server-list").click();
}

const row = (page: Page, id: string) =>
  page.locator(`[data-testid="server-row"][data-id="${id}"]`);

test("a server's recordings are listed by device, and one opens read from the server", async ({
  page,
}) => {
  const first = upload("platform-rover-1", "rover-1");
  const second = upload("platform-rover-2", "rover-2");

  await listServer(page, serverUrl);

  await expect(row(page, first)).toBeVisible();
  await expect(row(page, second)).toBeVisible();
  await expect(row(page, second)).toContainText("platform-rover-2.mcap");
  await expect(row(page, second)).toContainText(/rover-2 · 20 s · [\d.]+ kB/);
  await expect(
    page.getByText(
      "A server without sign-in answers only programs on its own computer.",
    ),
  ).toBeVisible();
  await expect(page.getByTestId("server-account")).toHaveCount(0);

  await page.screenshot({ path: "test-results/live-platform-list.png" });

  await page.getByTestId("server-device").click();
  await page.getByRole("option", { name: "rover-2" }).click();
  await expect(row(page, first)).toHaveCount(0);
  await expect(page.getByTestId("server-row")).toHaveCount(1);
  await expect(page.getByRole("listbox")).toHaveCount(0);
  await page.screenshot({ path: "test-results/live-platform-device.png" });

  await row(page, second).click();

  await expect(page.getByTestId("live")).toHaveAttribute(
    "data-state",
    "connected",
    { timeout: 15_000 },
  );
  await expect(page.getByTestId("playback-bar")).toBeVisible();
  // The recording's own topics, read from the server: what the same file offers.
  await expect(page.getByTestId("dashboard-suggestion")).toHaveCount(4);
  await page.screenshot({ path: "test-results/live-platform-open.png" });
});

test("the server listed last is listed again when the home screen shows", async ({
  page,
}) => {
  const id = upload("platform-again", "rover-1");
  await listServer(page, serverUrl);
  await expect(row(page, id)).toBeVisible();

  await page.reload();
  await page.getByTestId("source-kind-files").click();

  await expect(page.getByTestId("server-address")).toHaveValue(serverUrl);
  await expect(row(page, id)).toBeVisible();
});

test("a server that is not there is said to be unreachable", async ({
  page,
}) => {
  const nowhere = `http://127.0.0.1:${await freePort()}`;

  await listServer(page, nowhere);

  await expect(page.getByTestId("server-problem")).toContainText(
    `nothing answers at ${nowhere}`,
  );
  await expect(page.getByTestId("server-recordings")).toHaveCount(0);
});

/** Opens the timeline and waits for its tracks' first counts, in milliseconds since `from`. */
async function tracksAfter(page: Page, from: number): Promise<number> {
  const toggle = page.getByTestId("timeline-toggle");
  if ((await toggle.getAttribute("aria-expanded")) !== "true")
    await toggle.click();
  await expect(page.getByTestId("timeline-canvas")).toHaveAttribute(
    "data-answers",
    /^[1-9]/,
    { timeout: 15_000 },
  );
  return Date.now() - from;
}

test("a recording opens from the server about as quickly as from disk", async ({
  page,
}) => {
  const id = upload("platform-timing-server", "rover-1");
  const fromFile = async (name: string) => {
    await page.goto(PAGE);
    await page.getByTestId("source-kind-files").click();
    await page.getByTestId("recording-from-files").click();
    await page.getByTestId("source-paths").fill(recording(name));
    const from = Date.now();
    await page.getByTestId("bridge-connect").click();
    return tracksAfter(page, from);
  };
  // Once first, so neither measure pays for the page's first timeline.
  await fromFile("platform-timing-warm");
  const fromDisk = await fromFile("platform-timing-disk");

  await listServer(page, serverUrl);
  await expect(row(page, id)).toBeVisible();
  const from = Date.now();
  await row(page, id).click();
  const fromServer = await tracksAfter(page, from);

  test.info().annotations.push({
    type: "time to first tracks",
    description: `from disk ${fromDisk} ms, from the server ${fromServer} ms`,
  });
  console.log(
    `time to first tracks: from disk ${fromDisk} ms, from the server ${fromServer} ms`,
  );
  // Loopback adds a few requests; anything near a second more means a whole read.
  expect(fromServer).toBeLessThan(fromDisk + 1000);
});

/** A program this spec started, and what it has said on its standard output so far. */
function started(
  program: string,
  args: string[],
  options: { cwd?: string; env?: NodeJS.ProcessEnv },
) {
  const child = spawn(program, args, {
    ...options,
    stdio: ["ignore", "pipe", "pipe"],
  });
  let said = "";
  const hear = (chunk: Buffer) => {
    said += chunk.toString();
  };
  child.stdout?.on("data", hear);
  child.stderr?.on("data", hear);
  /** Answers the first match of `pattern` in what it says; rejects if it ends first. */
  const until = (pattern: RegExp) =>
    new Promise<RegExpExecArray>((resolve, reject) => {
      const look = () => {
        const found = pattern.exec(said);
        if (found) {
          child.stdout?.off("data", look);
          child.stderr?.off("data", look);
          resolve(found);
        }
      };
      child.stdout?.on("data", look);
      child.stderr?.on("data", look);
      child.once("exit", (code) =>
        reject(new Error(`${program} ended (${code}): ${said}`)),
      );
      look();
    });
  return { child, until };
}

test.describe("a server under sign-in", () => {
  const ORGANIZATION = "org_e2e";
  const ADMIN = { email: "admin@example.com", password: "e2e-sign-in-pass" };
  let postgres = "";
  let auth: ChildProcess | null = null;
  let signedServer: ChildProcess | null = null;
  let signedUrl = "";
  let signedData = "";
  let apiKey = "";
  let authUrl = "";

  test.skip(
    Boolean(process.env.DISRUPT_SKIP_POSTGRES),
    "DISRUPT_SKIP_POSTGRES skips the tests that need PostgreSQL in Docker",
  );

  test.beforeAll(async () => {
    test.setTimeout(180_000);
    postgres = execFileSync(
      "docker",
      [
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
      ],
      { encoding: "utf8" },
    ).trim();
    const pgPort = execFileSync("docker", ["port", postgres, "5432/tcp"], {
      encoding: "utf8",
    })
      .split("\n")[0]
      ?.split(":")
      .pop();
    const authPort = await freePort();
    authUrl = `http://127.0.0.1:${authPort}`;
    const env = {
      ...process.env,
      DATABASE_URL: `postgres://postgres:disrupt-test@127.0.0.1:${pgPort}/platform`,
      BETTER_AUTH_URL: authUrl,
      BETTER_AUTH_SECRET: randomBytes(32).toString("hex"),
      DISRUPT_AUTH_LISTEN: `127.0.0.1:${authPort}`,
      DISRUPT_PLATFORM_ORGANIZATION: ORGANIZATION,
      DISRUPT_AUTH_ADMIN_EMAIL: ADMIN.email,
      DISRUPT_AUTH_ADMIN_PASSWORD: ADMIN.password,
    };
    // PostgreSQL takes a few seconds to take connections, and the service ends when
    // it cannot reach it, so it is started until it listens.
    const until = Date.now() + 90_000;
    for (;;) {
      const service = started(
        "node",
        ["--experimental-strip-types", "src/main.ts"],
        { cwd: path.join(ROOT, "apps", "platform-auth"), env },
      );
      try {
        await service.until(/sign-in listening/);
        auth = service.child;
        break;
      } catch (error) {
        if (Date.now() > until) throw error;
        await new Promise((r) => setTimeout(r, 500));
      }
    }

    signedData = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-platform-auth-"));
    const platform = started(
      PROGRAM,
      [
        "serve",
        "--listen",
        "127.0.0.1:0",
        "--data",
        signedData,
        "--auth",
        authUrl,
      ],
      {
        env: { ...process.env, DISRUPT_PLATFORM_ORGANIZATION: ORGANIZATION },
      },
    );
    signedServer = platform.child;
    signedUrl = (await platform.until(/listening on (http:\/\/\S+)/))[1] ?? "";

    // An API key of the organisation's, made by its admin, for uploading.
    const ask = (route: string, body: unknown, token?: string) =>
      fetch(`${authUrl}${route}`, {
        method: "POST",
        headers: {
          "content-type": "application/json",
          origin: authUrl,
          ...(token ? { authorization: `Bearer ${token}` } : {}),
        },
        body: JSON.stringify(body),
      });
    const session = (await (await ask("/api/auth/sign-in/email", ADMIN)).json())
      .token as string;
    const made = await ask(
      "/api/auth/api-key/create",
      {
        organizationId: ORGANIZATION,
        name: "e2e-rover",
        metadata: { role: "member" },
      },
      session,
    );
    apiKey = (await made.json()).key as string;
  });

  test.afterAll(() => {
    signedServer?.kill();
    auth?.kill();
    if (postgres) {
      try {
        execFileSync("docker", ["rm", "--force", postgres]);
      } catch {
        // Gone already.
      }
    }
    if (signedData) rmSync(signedData, { recursive: true, force: true });
  });

  test("a person signs in by a code typed on the server's page, opens a recording, and signs out", async ({
    page,
    context,
  }) => {
    const id = upload("platform-signed-in", "rover-1", signedUrl, apiKey);

    await listServer(page, signedUrl);

    const account = page.getByTestId("server-account");
    await expect(account).toHaveAttribute("data-state", "signed_out");
    await expect(account).toContainText("wants a sign-in");
    // The refusal is the account line's to explain, not the listing's.
    await expect(page.getByTestId("server-problem")).toHaveCount(0);
    await expect(row(page, id)).toHaveCount(0);

    await page.getByTestId("server-sign-in").click();

    await expect(account).toHaveAttribute("data-state", "waiting");
    const code = page.getByTestId("server-code");
    await expect(code).toHaveText(/^[A-Z0-9]{4}-[A-Z0-9]{4}$/);
    const where = page.getByTestId("server-page");
    await expect(where).toHaveText(`${new URL(authUrl).host}/device`);
    await page.screenshot({ path: "test-results/live-platform-code.png" });

    // The sign-in page, in a tab of its own, as a browser beside the app would show it.
    const signIn = await context.newPage();
    await signIn.goto((await where.getAttribute("title")) ?? "");
    await expect(signIn.locator("#code")).toHaveValue(
      ((await code.textContent()) ?? "").replace("-", ""),
    );
    await signIn.locator("#email").fill(ADMIN.email);
    await signIn.locator("#password").fill(ADMIN.password);
    await signIn.getByRole("button", { name: "Sign in" }).click();
    await expect(
      signIn.getByRole("heading", { name: "Signed in" }),
    ).toBeVisible();
    await signIn.close();

    await expect(account).toHaveAttribute("data-state", "signed_in", {
      timeout: 15_000,
    });
    await expect(page.getByTestId("server-holder")).toHaveText(
      `Signed in as ${ADMIN.email} · admin`,
    );
    await expect(row(page, id)).toBeVisible();
    await page.screenshot({ path: "test-results/live-platform-signed-in.png" });

    await row(page, id).click();
    await expect(page.getByTestId("live")).toHaveAttribute(
      "data-state",
      "connected",
      { timeout: 15_000 },
    );
    // The recording's own topics, read from the server with the session's token.
    await expect(page.getByTestId("dashboard-suggestion")).toHaveCount(4);

    await listServer(page, signedUrl);
    await expect(account).toHaveAttribute("data-state", "signed_in");
    await page.getByTestId("server-sign-out").click();

    await expect(account).toHaveAttribute("data-state", "signed_out");
    await expect(row(page, id)).toHaveCount(0);
  });

  test("a sign-in waited on can be given up", async ({ page }) => {
    await listServer(page, signedUrl);
    await page.getByTestId("server-sign-in").click();
    const account = page.getByTestId("server-account");
    await expect(account).toHaveAttribute("data-state", "waiting");

    await page.getByTestId("server-cancel").click();

    await expect(account).toHaveAttribute("data-state", "signed_out");
    await expect(page.getByTestId("server-code")).toHaveCount(0);
  });
});
