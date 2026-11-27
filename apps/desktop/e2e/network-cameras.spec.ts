import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { networkInterfaces, tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { frameCount, traceView } from "./helpers";

/**
 * Cameras of a machine reached over a network, against a viam-server of its own on
 * 18131 with two of Disrupt's clock cameras, bound to this computer's address on its
 * network rather than to loopback, so the engine reaches it as it would a robot on
 * Wi-Fi. There a camera is taken only while something shows it or a recording by hand
 * is on, so these tests ask the engine for the newest picture it holds and check how
 * old it is: fresh while a camera is wanted, stale once it is not.
 *
 * Its own engine (`?port=4808&token=network`), recording into a folder of its own,
 * since a recording by hand changes what every connection to the engine sees.
 */

const ENGINE = { url: "ws://127.0.0.1:4808", token: "network" };
const PAGE = "/?port=4808&token=network#/timeline";
const PORT = 18131;
const ROOT = path.resolve(__dirname, "../../..");
const MODULE = path.join(ROOT, "target/robot-module/disrupt-robot-network");
/** A camera wanted is taken at least ten times a second; room for a busy computer. */
const FRESH_MS = 400;
/** Long enough after a camera stops being wanted for its pictures to have stopped. */
const SETTLE_MS = 2500;

/** This computer's address on its network: what a robot beside it would reach. */
function networkAddress(): string | undefined {
  for (const addresses of Object.values(networkInterfaces())) {
    for (const address of addresses ?? []) {
      if (address.family === "IPv4" && !address.internal)
        return address.address;
    }
  }
  return undefined;
}

const HOST = networkAddress();
const ADDRESS = `${HOST}:${PORT}`;

test.describe.configure({ mode: "serial" });
test.skip(HOST === undefined, "this computer has no address on a network");

let viamServer: ChildProcess | null = null;

function listening(port: number): Promise<boolean> {
  return new Promise((resolve) => {
    const socket = createConnection({ host: HOST, port });
    socket.once("connect", () => {
      socket.destroy();
      resolve(true);
    });
    socket.once("error", () => resolve(false));
  });
}

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

/** When the newest picture of `camera` the engine holds was taken, or null for none. */
async function newest(camera: string): Promise<bigint | null> {
  const now = BigInt(Date.now()) * 1_000_000n;
  try {
    const picture = await engine((link) => link.image(camera, undefined, now));
    return picture.tNs;
  } catch {
    return null;
  }
}

/** How old the newest picture of `camera` is, in ms, or null when there is none. */
async function newestAge(camera: string): Promise<number | null> {
  const taken = await newest(camera);
  return taken === null
    ? null
    : Number((BigInt(Date.now()) * 1_000_000n - taken) / 1_000_000n);
}

/** Waits until `camera`'s newest picture is fresh, as while it is taken. */
async function expectTaken(camera: string) {
  await expect
    .poll(() => newestAge(camera), { timeout: 15_000 })
    .not.toBeNull();
  await expect
    .poll(async () => (await newestAge(camera)) ?? Number.POSITIVE_INFINITY)
    .toBeLessThan(FRESH_MS);
}

/**
 * Checks `camera` has stopped being taken: once it has had time to stop, no newer
 * picture of it arrives in a second, which at ten a second would hold ten.
 */
async function expectNotTaken(camera: string) {
  await new Promise((resolve) => setTimeout(resolve, SETTLE_MS));
  const before = await newest(camera);
  await new Promise((resolve) => setTimeout(resolve, 1000));
  expect(await newest(camera)).toBe(before);
}

test.beforeAll(async () => {
  // Building the module and starting viam-server can take minutes on a busy computer.
  test.setTimeout(300_000);
  execFileSync("go", ["build", "-o", MODULE, "."], {
    cwd: path.join(ROOT, "modules/robot"),
    stdio: "inherit",
  });
  const dir = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-network-"));
  const file = path.join(dir, "machine.json");
  writeFileSync(
    file,
    JSON.stringify({
      network: { bind_address: ADDRESS },
      modules: [{ type: "local", name: "disrupt", executable_path: MODULE }],
      components: [
        {
          name: "clockcam",
          api: "rdk:component:camera",
          model: "disrupt:sim:clockcamera",
          attributes: { width: 320, height: 240 },
        },
        {
          name: "clockcam2",
          api: "rdk:component:camera",
          model: "disrupt:sim:clockcamera",
          attributes: { width: 320, height: 240 },
        },
        {
          name: "clock1",
          api: "rdk:component:sensor",
          model: "disrupt:sim:clock",
        },
      ],
    }),
  );
  viamServer = spawn("viam-server", ["-config", file], { stdio: "ignore" });
  await expect.poll(() => listening(PORT), { timeout: 60_000 }).toBe(true);
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine()).catch(() => undefined);
  viamServer?.kill("SIGTERM");
});

const cameraButton = (page: Page) =>
  page.getByRole("button", { name: "Camera", exact: true });
const tile = (page: Page, camera: string) =>
  page.locator(`[data-testid="camera-tile"][data-camera="${camera}"]`);
const picture = (page: Page, camera: string) =>
  tile(page, camera).getByTestId("camera-panel-picture");
const recordingsButton = (page: Page) => page.getByTestId("recordings");

/** Connects the engine to the machine, opens the timeline, and waits for its cameras. */
async function connectAndOpen(page: Page) {
  await engine((link) => link.connectMachine(ADDRESS));
  await page.goto(PAGE);
  await expect(page.getByTestId("machine")).toHaveAttribute(
    "data-state",
    "connected",
    { timeout: 30_000 },
  );
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
  await expect(cameraButton(page)).toBeVisible({ timeout: 30_000 });
}

test("takes no pictures of a camera nobody shows", async ({ page }) => {
  await connectAndOpen(page);

  await expectNotTaken("clockcam");
  await expectNotTaken("clockcam2");
});

test("shows a camera live, and keeps taking it while the plots are paused", async ({
  page,
}) => {
  await connectAndOpen(page);
  await cameraButton(page).click();
  await expect(picture(page, "clockcam")).toHaveAttribute(
    "data-moment",
    "live",
  );
  const first = await picture(page, "clockcam").getAttribute("data-t-ns");
  // Live: the picture on screen keeps changing.
  await expect
    .poll(() => picture(page, "clockcam").getAttribute("data-t-ns"))
    .not.toBe(first);
  await expectTaken("clockcam");

  // Paused, the tile shows a moment past and asks for nothing live, but it is still
  // on screen, so the camera is still taken and recorded.
  await traceView(page).focus();
  await page.keyboard.press("ArrowLeft");
  await expect(page.getByRole("button", { name: "Live" })).toHaveAttribute(
    "aria-pressed",
    "false",
  );
  await expect(picture(page, "clockcam")).toHaveAttribute(
    "data-moment",
    /^at\|/,
  );
  await page.waitForTimeout(SETTLE_MS);
  await expectTaken("clockcam");
  // The camera not shown is still not taken.
  await expectNotTaken("clockcam2");
  await page.screenshot({ path: "test-results/network-cameras-paused.png" });
});

test("stops taking a camera once nothing shows it", async ({ page }) => {
  await connectAndOpen(page);
  await cameraButton(page).click();
  await expect(picture(page, "clockcam")).toHaveAttribute(
    "data-moment",
    "live",
  );
  await expectTaken("clockcam");

  await cameraButton(page).click();
  await expect(tile(page, "clockcam")).toHaveCount(0);

  await expectNotTaken("clockcam");
});

test("takes every camera while a recording by hand is on", async ({ page }) => {
  await connectAndOpen(page);
  const header = page.locator("header");
  await header.getByRole("button", { name: "Record", exact: true }).click();
  await expect(recordingsButton(page)).toHaveAttribute(
    "data-recording",
    "named",
  );

  await expectTaken("clockcam");
  await expectTaken("clockcam2");

  await header.getByRole("button", { name: "End recording" }).click();
  await expect(recordingsButton(page)).toHaveAttribute(
    "data-recording",
    "auto",
  );
  await expectNotTaken("clockcam");
  await expectNotTaken("clockcam2");
});

/** A dashboard of one stack: the camera's tab behind a plot's. */
const BEHIND = {
  id: "behind",
  name: "Behind",
  layout: {
    kind: "tabs",
    active: 1,
    panels: [
      { kind: "camera", id: "camera", camera: "clockcam" },
      { kind: "plot", id: "plot", signals: ["clock1/unix_ms"] },
    ],
  },
};

test("takes a dashboard's camera only while its tab is shown", async ({
  page,
}) => {
  await engine((link) => link.connectMachine(ADDRESS));
  await engine((link) => link.saveDashboard(ADDRESS, BEHIND, true));
  await page.goto(PAGE.replace("#/timeline", "#/dashboards"));
  await expect(page.getByTestId("dashboards")).toHaveAttribute(
    "data-shown",
    "behind",
    { timeout: 30_000 },
  );
  const cameraPanel = page.locator(
    '[data-testid="dashboard-panel"][data-panel-id="camera"]',
  );
  await expect(cameraPanel).toBeHidden();

  await expectNotTaken("clockcam");

  await page
    .locator('[data-testid="dashboard-tab"][data-panel-id="camera"]')
    .click();
  await expect(cameraPanel).toBeVisible();
  await expect(cameraPanel.getByTestId("camera-panel-picture")).toHaveAttribute(
    "data-t-ns",
    /^\d+$/,
    { timeout: 15_000 },
  );
  await expectTaken("clockcam");
});
