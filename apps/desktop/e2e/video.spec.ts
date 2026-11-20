import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { clockOn, installClockReader } from "./clock-camera";
import { frameCount, traceView } from "./helpers";

/**
 * Video on the same timeline as the traces, against a viam-server of its own on 18108
 * running Disrupt's clock cameras (`modules/robot/clockcamera`), whose every picture
 * shows the moment it was taken as a code read back here off the screen. So these
 * tests check the picture on screen is the right one for the moment under the
 * pointer, and that the time beside it is the camera's own, not merely that pictures
 * arrive.
 *
 * `clockcam` holds each answer back 150 ms after taking the picture, as a real
 * camera's exposure and readout do, so a picture timed when it arrived would be off
 * by that much.
 */

const ENGINE = { url: "ws://127.0.0.1:4792", token: "video" };
const PAGE = "/?port=4792&token=video#/timeline";
const PORT = 18108;
const ADDRESS = `localhost:${PORT}`;
const ROOT = path.resolve(__dirname, "../../..");
const MODULE = path.join(ROOT, "target/robot-module/disrupt-robot-video");
const LATENCY_MS = 150;
/** A camera nobody shows is taken ten times a second; room for a busy computer. */
const KEPT_GAP_MS = 250;

test.describe.configure({ mode: "serial" });

let viamServer: ChildProcess | null = null;

function listening(port: number): Promise<boolean> {
  return new Promise((resolve) => {
    const socket = createConnection({ host: "127.0.0.1", port });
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

test.beforeAll(async () => {
  // Building the module and starting viam-server can take minutes on a busy computer.
  test.setTimeout(300_000);
  execFileSync("go", ["build", "-o", MODULE, "."], {
    cwd: path.join(ROOT, "modules/robot"),
    stdio: "inherit",
  });
  const dir = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-video-"));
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
          attributes: { width: 320, height: 240, latency_ms: LATENCY_MS },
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
const strip = (page: Page) => page.getByTestId("camera-panel");
const tile = (page: Page, camera: string) =>
  page.locator(`[data-testid="camera-tile"][data-camera="${camera}"]`);
const picture = (scope: Locator) => scope.getByTestId("camera-panel-picture");
const recordingsButton = (page: Page) => page.getByTestId("recordings");

/** Connects the engine to the machine, opens the timeline, and waits for its cameras. */
async function connectAndOpen(page: Page) {
  await installClockReader(page);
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

/** Points at a fraction of the way across the first plot. */
async function pointAt(page: Page, across: number) {
  const box = await page.getByTestId("plot-body").first().boundingBox();
  if (!box) throw new Error("the plot is not on screen");
  await page.mouse.move(box.x + box.width * across, box.y + box.height / 2);
}

/**
 * What a camera's tile shows: the moment asked for (null when live), when the panel
 * says the picture was taken, and when the picture itself says it was, in ms.
 */
async function shown(page: Page, camera: string) {
  // Read at once, in one task, so the label and the picture are of the same draw.
  const read = await page.evaluate((name) => {
    const found = document.querySelector(
      `[data-testid="camera-tile"][data-camera="${name}"] canvas`,
    );
    if (!(found instanceof HTMLCanvasElement)) return null;
    return {
      moment: found.dataset.moment ?? null,
      taken: found.dataset.tNs ?? null,
      missing: found.hasAttribute("data-missing"),
      code: (
        window as unknown as {
          __readClock: (c: HTMLCanvasElement) => number | null;
        }
      ).__readClock(found),
    };
  }, camera);
  const moment = read?.moment ?? null;
  return {
    moment,
    missing: read?.missing ?? false,
    atMs: moment?.startsWith("at|")
      ? Number(BigInt(moment.slice(3)) / 1_000_000n)
      : null,
    takenNs: read?.taken ? BigInt(read.taken) : null,
    codeMs: read?.code ?? null,
  };
}

/** Waits until the tile shows a picture of a new moment, then says what it shows. */
async function settled(page: Page, camera: string, before: string | null) {
  await expect
    .poll(() => picture(tile(page, camera)).getAttribute("data-moment"))
    .not.toBe(before);
  return shown(page, camera);
}

/**
 * Moves the pointer left across the plot until `clockcam` shows a moment between a
 * second after `fromMs` and half a second before `toMs`, and says what it shows.
 */
async function momentBefore(page: Page, fromMs: number, toMs: number) {
  let before = await picture(tile(page, "clockcam")).getAttribute(
    "data-moment",
  );
  for (let across = 0.97; across > 0.2; across -= 0.03) {
    await pointAt(page, across);
    const seen = await settled(page, "clockcam", before);
    before = seen.moment;
    if (seen.atMs === null || seen.atMs > toMs - 500) continue;
    if (seen.atMs < fromMs + 1000) break;
    expect(seen.missing, "a picture of a moment before it was shown").toBe(
      false,
    );
    expect(seen.codeMs).not.toBeNull();
    return { ...seen, atMs: seen.atMs, codeMs: seen.codeMs ?? 0 };
  }
  throw new Error("no moment of the plot fell before the camera was shown");
}

test("shows a camera live, timed when the camera took the picture", async ({
  page,
}) => {
  await connectAndOpen(page);

  await cameraButton(page).click();
  await expect(picture(tile(page, "clockcam"))).toHaveAttribute(
    "data-moment",
    "live",
  );
  await expect(picture(tile(page, "clockcam"))).toHaveAttribute(
    "data-t-ns",
    /^\d+$/,
  );

  // Several pictures in a row, each read off the screen.
  for (let i = 0; i < 5; i += 1) {
    const { takenNs, codeMs } = await shown(page, "clockcam");
    expect(codeMs).not.toBeNull();
    // The time beside the picture is the one in it, to the millisecond, though
    // the camera answered 150 ms after taking it.
    expect(takenNs !== null && Number(takenNs / 1_000_000n)).toBe(codeMs);
    await page.waitForTimeout(150);
  }
  await expect(strip(page).getByText("Live", { exact: true })).toBeVisible();
  await page.screenshot({ path: "test-results/video-live.png" });
});

test("shows what a camera saw while nobody was showing it", async ({
  page,
}) => {
  await connectAndOpen(page);
  const hiddenFrom = Date.now();
  await page.waitForTimeout(3000);
  const opened = Date.now();

  await cameraButton(page).click();
  await expect(picture(tile(page, "clockcam"))).toHaveAttribute(
    "data-t-ns",
    /^\d+$/,
  );

  const seen = await momentBefore(page, hiddenFrom, opened);
  // The newest picture taken by then, at most a tenth of a second or so before it.
  expect(seen.codeMs).toBeLessThanOrEqual(seen.atMs);
  expect(seen.atMs - seen.codeMs).toBeLessThan(KEPT_GAP_MS);
  expect(Number((seen.takenNs ?? 0n) / 1_000_000n)).toBe(seen.codeMs);
  await expect(page.getByTestId("camera-missing")).toHaveCount(0);
});

test("shows two cameras side by side, each at the moment under the pointer", async ({
  page,
}) => {
  await connectAndOpen(page);
  const hiddenFrom = Date.now();
  await page.waitForTimeout(3000);
  const opened = Date.now();
  await cameraButton(page).click();

  await strip(page)
    .getByRole("group", { name: "Cameras" })
    .getByText("clockcam2", { exact: true })
    .click();

  await expect(page.getByTestId("camera-tile")).toHaveCount(2);
  // Paused, so the moment under a still pointer stays put while both are looked at.
  await traceView(page).focus();
  await page.keyboard.press("ArrowLeft");
  await expect(page.getByRole("button", { name: "Live" })).toHaveAttribute(
    "aria-pressed",
    "false",
  );
  // A moment before either was shown: each shows the picture it took by then.
  const { atMs, moment } = await momentBefore(page, hiddenFrom, opened);
  for (const camera of ["clockcam", "clockcam2"]) {
    await expect(picture(tile(page, camera))).toHaveAttribute(
      "data-moment",
      moment ?? "",
    );
    const seen = await shown(page, camera);
    expect(seen.atMs).toBe(atMs);
    expect(seen.codeMs).not.toBeNull();
    expect(seen.codeMs ?? 0).toBeLessThanOrEqual(atMs);
    expect(atMs - (seen.codeMs ?? 0)).toBeLessThan(KEPT_GAP_MS);
  }
  await page.screenshot({ path: "test-results/video-two-cameras.png" });

  // The last camera shown stays.
  const toggles = strip(page).getByRole("group", { name: "Cameras" });
  await toggles.getByText("clockcam", { exact: true }).click();
  await expect(page.getByTestId("camera-tile")).toHaveCount(1);
  await toggles.getByText("clockcam2", { exact: true }).click();
  await expect(page.getByTestId("camera-tile")).toHaveCount(1);
  await expect(tile(page, "clockcam2")).toBeVisible();
});

test("plays back the picture taken by the moment under the pointer, as it moves", async ({
  page,
}) => {
  await connectAndOpen(page);
  // Recorded by hand with no camera shown at all.
  const header = page.locator("header");
  await header.getByRole("button", { name: "Record", exact: true }).click();
  await expect(recordingsButton(page)).toHaveAttribute(
    "data-recording",
    "named",
  );
  await page.waitForTimeout(4000);
  await header.getByRole("button", { name: "End recording" }).click();
  await expect(recordingsButton(page)).toHaveAttribute(
    "data-recording",
    "auto",
  );
  await recordingsButton(page).click();
  await page
    .getByTestId("recording")
    .filter({ hasNotText: "Recording now" })
    .filter({ hasText: /^Recording/ })
    .first()
    .getByRole("button", { name: /^Play back/ })
    .click();
  await expect(page.getByTestId("playback")).toContainText("Playing back");

  await cameraButton(page).click();
  await expect(picture(tile(page, "clockcam"))).toHaveAttribute(
    "data-t-ns",
    /^\d+$/,
  );

  // Swept left to right, each picture is the newest taken by the moment under the
  // pointer, so the pictures move forward with it.
  const codes: number[] = [];
  let before = await picture(tile(page, "clockcam")).getAttribute(
    "data-moment",
  );
  for (let across = 0.2; across <= 0.95; across += 0.05) {
    await pointAt(page, across);
    const seen = await settled(page, "clockcam", before);
    before = seen.moment;
    if (seen.missing || seen.atMs === null || seen.codeMs === null) continue;
    expect(seen.codeMs).toBeLessThanOrEqual(seen.atMs);
    expect(seen.atMs - seen.codeMs).toBeLessThan(KEPT_GAP_MS);
    expect(Number((seen.takenNs ?? 0n) / 1_000_000n)).toBe(seen.codeMs);
    codes.push(seen.codeMs);
  }
  expect(codes.length).toBeGreaterThanOrEqual(5);
  expect(codes).toEqual([...codes].sort((a, b) => a - b));
  expect(new Set(codes).size).toBeGreaterThanOrEqual(5);
  await page.screenshot({ path: "test-results/video-playback.png" });
});

// The reader of the clock camera's code is shared with the video benchmark; one
// picture read right here keeps it honest.
test("reads the clock camera's code back off the screen", async ({ page }) => {
  await connectAndOpen(page);
  await cameraButton(page).click();
  await expect(picture(tile(page, "clockcam"))).toHaveAttribute(
    "data-t-ns",
    /^\d+$/,
  );

  const code = await clockOn(page, "camera-panel-picture");

  expect(code).not.toBeNull();
  expect(Math.abs((code ?? 0) - Date.now())).toBeLessThan(10_000);
});
