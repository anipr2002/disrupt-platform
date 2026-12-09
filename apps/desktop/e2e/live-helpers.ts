import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdtempSync } from "node:fs";
import {
  createServer,
  type Server,
  type Socket,
  connect as tcp,
} from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";

/**
 * What the specs of a source in the app share (`playwright.live.config.ts`): the page on
 * their own engine, foxglove_bridge on ROS 2 in the containers of `scripts/ros/`, a TCP
 * proxy in front of it that a test can cut, and a recording made fresh for the run.
 *
 * The app keeps a dashboard per address and per set of files, and the engine keeps them
 * for the whole run, so each test reaches the bridge through a proxy of its own and
 * opens a copy of the recording of its own: every test starts on a dashboard no other
 * test has touched.
 */

export const PAGE = `/?port=${process.env.DISRUPT_LIVE_ENGINE_PORT ?? 4810}&token=live`;
export const BRIDGE_PORT = 18765;

/** Whether something answers at a TCP port on this computer. */
export const answers = (port: number) =>
  new Promise<boolean>((resolve) => {
    const socket = tcp(port, "127.0.0.1");
    socket.once("connect", () => {
      socket.destroy();
      resolve(true);
    });
    socket.once("error", () => resolve(false));
  });

/** Skips a spec when ROS is turned off, and fails it when the containers are not up. */
export function needsRos() {
  test.beforeAll(async () => {
    test.skip(!!process.env.DISRUPT_SKIP_ROS, "DISRUPT_SKIP_ROS is set");
    if (!(await answers(BRIDGE_PORT))) {
      throw new Error(
        `nothing answers at 127.0.0.1:${BRIDGE_PORT}: start the ROS containers with \`docker compose -f scripts/ros/compose.yaml up -d --wait\``,
      );
    }
  });
}

/** A port nothing listens on now. */
export async function freePort(): Promise<number> {
  const server = createServer();
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  await new Promise<void>((resolve) => server.close(() => resolve()));
  if (!address || typeof address === "string") throw new Error("no port");
  return address.port;
}

/**
 * A TCP proxy on a port of its own to foxglove_bridge, so a test can take the bridge
 * away from the app (`cut`) and give it back (`restore`) without touching the shared
 * containers.
 */
export class BridgeProxy {
  private server: Server | null = null;
  private readonly sockets = new Set<Socket>();

  private constructor(
    readonly port: number,
    private readonly target: number,
  ) {}

  static async start(target = BRIDGE_PORT): Promise<BridgeProxy> {
    const proxy = new BridgeProxy(await freePort(), target);
    await proxy.restore();
    return proxy;
  }

  /** The address the app is given. */
  get url() {
    return `ws://127.0.0.1:${this.port}`;
  }

  /** Listens again, forwarding each connection to the bridge. */
  async restore() {
    const server = createServer((client) => {
      const upstream = tcp(this.target, "127.0.0.1");
      for (const socket of [client, upstream]) {
        this.sockets.add(socket);
        socket.on("close", () => this.sockets.delete(socket));
        socket.on("error", () => {
          client.destroy();
          upstream.destroy();
        });
      }
      client.pipe(upstream);
      upstream.pipe(client);
    });
    await new Promise<void>((resolve, reject) => {
      server.once("error", reject);
      server.listen(this.port, "127.0.0.1", resolve);
    });
    this.server = server;
  }

  /** Drops every connection at once and stops listening, as a bridge that went away. */
  async cut() {
    for (const socket of this.sockets) socket.destroy();
    this.sockets.clear();
    const server = this.server;
    this.server = null;
    if (server)
      await new Promise<void>((resolve) => server.close(() => resolve()));
  }
}

/**
 * Where the recording the specs open lives, made once a run by
 * `e2e/fixtures/make_recording.py` (twenty seconds of `/demo/sine`, `/demo/array`,
 * `/gps/fix` and `/scan`; its docstring says what each holds).
 */
function recordingFolder(): string {
  process.env.DISRUPT_E2E_LIVE_RECORDING ??= mkdtempSync(
    path.join(tmpdir(), "disrupt-e2e-live-recording-"),
  );
  const folder = process.env.DISRUPT_E2E_LIVE_RECORDING;
  const made = path.join(folder, "demo.mcap");
  if (!existsSync(made)) {
    execFileSync(
      "uv",
      [
        "run",
        "--with",
        "mcap==1.6.0",
        "python",
        "-I",
        path.join(__dirname, "fixtures", "make_recording.py"),
        made,
      ],
      { stdio: "inherit" },
    );
  }
  return folder;
}

/** A copy of the recording, under a name of the test's own, so its dashboard is too. */
export function recording(name: string): string {
  const folder = recordingFolder();
  const copy = path.join(folder, `${name}.mcap`);
  if (!existsSync(copy)) copyFileSync(path.join(folder, "demo.mcap"), copy);
  return copy;
}

/** Connects to a Foxglove WebSocket server from the home screen, and waits until it answers. */
export async function connectBridge(page: Page, url: string) {
  await page.goto(PAGE);
  await page.getByTestId("connect-bridge").click();
  await page.getByTestId("bridge-address").fill(url);
  await page.getByTestId("bridge-connect").click();
  await expect(page.getByTestId("live")).toHaveAttribute(
    "data-state",
    "connected",
    { timeout: 15_000 },
  );
}

/** Opens a recording from the home screen by its path, and waits until it is open. */
export async function openRecording(page: Page, file: string) {
  await page.goto(PAGE);
  await page.getByTestId("source-kind-files").click();
  await page.getByTestId("source-paths").fill(file);
  await page.getByTestId("bridge-connect").click();
  await expect(page.getByTestId("live")).toHaveAttribute(
    "data-state",
    "connected",
    { timeout: 15_000 },
  );
  await expect(page.getByTestId("playback-bar")).toBeVisible();
  // The loading screen covers the page until the panels have read the recording.
  await expect(page.getByTestId("recording-loader")).toHaveCount(0, {
    timeout: 30_000,
  });
}

/** Adds a panel of `type` (as Foxglove names it, `Plot`, `map`) from Add panel. */
export async function addPanel(page: Page, type: string) {
  await page.getByTestId("add-panel").click();
  await page
    .getByTestId("panel-menu")
    .locator(`[data-testid="panel-menu-item"][data-type="${type}"]`)
    .click();
  await expect(page.getByTestId("panel-menu")).toHaveCount(0);
}

/**
 * Opens Compare: from its pill while a recording is compared, else from the bar's ⋯
 * menu, where it waits while there is nothing compared (`live-page.tsx`).
 */
export async function openCompare(page: Page) {
  const pill = page.getByTestId("compare");
  if (await pill.isVisible()) await pill.click();
  else {
    await page.getByTestId("source-more").click();
    await page.getByTestId("source-more-compare").click();
  }
  await expect(page.getByTestId("compare-popup")).toBeVisible();
}

/** Shows the problems, from the bar's ⋯ menu, where they are whether or not there are any. */
export async function openProblems(page: Page) {
  await page.getByTestId("source-more").click();
  await page.getByTestId("source-more-problems").click();
}
