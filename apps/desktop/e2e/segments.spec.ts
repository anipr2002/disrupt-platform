import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { frameCount, sceneTrack, treeRow } from "./helpers";

/**
 * What a vision service finds in 3D, in the Scene, against a viam-server of its own
 * on 18112 running Disrupt's simulated segmenter (`modules/robot/simsegments`), which
 * finds the objects its configuration gives it in front of a camera a metre above the
 * world, looking down. Through an engine these tests have to themselves, which keeps
 * and records what is found.
 *
 * Each object is drawn in its label's colour; the bin's is pink, which nothing else in
 * this scene is, so counting pink pixels proves its points and box are drawn, not
 * merely received.
 */

const ENGINE = { url: "ws://127.0.0.1:4797", token: "segments" };
const PAGE = "/?port=4797&token=segments&viam=1#/timeline";
const PORT = 18112;
const ADDRESS = `localhost:${PORT}`;
const ROOT = path.resolve(__dirname, "../../..");
const MODULE = path.join(ROOT, "target/robot-module/disrupt-robot-segments");
/**
 * `labelColour("bin")`, pink from the signal palette: the camera's own cloud runs from
 * yellow through grey to blue, and the axes are red, green and blue, so nothing else in
 * this scene is near it.
 */
const BIN = [0xdc, 0x54, 0xbb];

test.describe.configure({ mode: "serial" });

let viamServer: ChildProcess | null = null;
let configFile = "";

// Beside the camera's own cloud, within the Scene's first view of the camera.
const bin = {
  label: "bin",
  translation: { x: 130, y: 0, z: 300 },
  box: { x: 100, y: 80, z: 60 },
};
const bottle = {
  label: "bottle",
  translation: { x: -130, y: 40, z: 320 },
  box: { x: 50, y: 50, z: 120 },
};
const crate = {
  label: "crate",
  translation: { x: -130, y: -110, z: 300 },
  box: { x: 70, y: 70, z: 70 },
};

/** Writes the machine's configuration; viam-server notices the file change itself. */
function configure(objects: object[]) {
  writeFileSync(
    configFile,
    JSON.stringify({
      network: { bind_address: ADDRESS },
      modules: [{ type: "local", name: "disrupt", executable_path: MODULE }],
      components: [
        {
          name: "sensor1",
          api: "rdk:component:sensor",
          model: "rdk:builtin:fake",
        },
        {
          name: "cam",
          api: "rdk:component:camera",
          model: "rdk:builtin:fake",
          attributes: { width: 64, height: 48 },
          frame: {
            parent: "world",
            translation: { x: 0, y: 0, z: 1000 },
            orientation: {
              type: "ov_degrees",
              value: { x: 0, y: 0, z: -1, th: 0 },
            },
          },
        },
      ],
      services: [
        {
          name: "segmenter",
          api: "rdk:service:vision",
          model: "disrupt:sim:segments",
          attributes: { camera_name: "cam", objects },
        },
      ],
    }),
  );
}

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
  configFile = path.join(
    mkdtempSync(path.join(tmpdir(), "disrupt-e2e-segments-")),
    "machine.json",
  );
  configure([bin, bottle]);
  viamServer = spawn("viam-server", ["-config", configFile], {
    stdio: "ignore",
  });
  await expect.poll(() => listening(PORT), { timeout: 60_000 }).toBe(true);
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine()).catch(() => undefined);
  viamServer?.kill("SIGTERM");
});

test.beforeEach(async ({ page }) => {
  await engine((link) => link.connectMachine(ADDRESS));
  await page.goto(PAGE);
  await page.evaluate(() => localStorage.clear());
  await page.reload();
});

const scenePage = (page: Page) =>
  page
    .getByRole("navigation", { name: "Places" })
    .getByRole("link", { name: "Scene", exact: true });

/** The line under the scene about what was found in `cam`. */
const line = (page: Page) =>
  page.locator('[data-layer="segments"] [data-camera="cam"]');
const picker = (page: Page) => line(page).getByTestId("scene-segmenter");

const foundAt = async (page: Page) =>
  BigInt((await line(page).getAttribute("data-t-ns")) ?? "0");

/** Opens the machine's Scene page, once the machine is read. */
async function openScene(page: Page) {
  await expect(page.getByTestId("machine")).toHaveAttribute(
    "data-state",
    "connected",
    { timeout: 30_000 },
  );
  await expect
    .poll(() => frameCount(page), { timeout: 30_000 })
    .toBeGreaterThan(0);
  await expect(scenePage(page)).toBeVisible({ timeout: 30_000 });
  await scenePage(page).click();
  await expect(page.getByTestId("scene")).toBeVisible();
  await stepBack(page);
}

/**
 * Takes the view a few steps further away: its first view fits the machine's frames,
 * here only the camera, so the objects beside it start at the edge.
 */
async function stepBack(page: Page) {
  await page.getByTestId("scene-view").focus();
  for (let i = 0; i < 3; i++) await page.keyboard.press("-");
}

/** How many pixels of the scene's canvas are the bin's pink. */
async function binPixels(page: Page) {
  const png = await page.getByTestId("scene-canvas").screenshot();
  return page.evaluate(
    async ([base64, [r, g, b]]) => {
      const image = new Image();
      image.src = `data:image/png;base64,${base64}`;
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = image.width;
      canvas.height = image.height;
      const context = canvas.getContext("2d");
      if (!context) throw new Error("no 2D context");
      context.drawImage(image, 0, 0);
      const { data } = context.getImageData(0, 0, image.width, image.height);
      let found = 0;
      for (let i = 0; i < data.length; i += 4) {
        const near =
          Math.abs(data[i] - r) < 24 &&
          Math.abs(data[i + 1] - g) < 24 &&
          Math.abs(data[i + 2] - b) < 24;
        if (near) found++;
      }
      return found;
    },
    [png.toString("base64"), BIN] as const,
  );
}

test("draws each object's points and box where the camera is, and says what was found", async ({
  page,
}) => {
  await openScene(page);
  const found = line(page);

  await expect(found).toHaveAttribute("data-objects", "2", { timeout: 30_000 });
  await expect(found).toHaveAttribute("data-labels", "bin,bottle");
  await expect(found).toHaveAttribute("data-service", "segmenter");
  await expect(found).toContainText(/^cam\s*segmenter\s*Off\s*2 objects/);
  await expect(found).toContainText(/[\d,]+ points \d\d:\d\d:\d\d\.\d{3}/);
  await expect(picker(page)).toHaveValue("segmenter");
  await expect
    .poll(() => binPixels(page), { timeout: 10_000 })
    .toBeGreaterThan(200);
  await page.screenshot({ path: "test-results/scene-segments.png" });

  // Each object is in the World tree under its camera, to select and inspect.
  const objects = page
    .getByTestId("scene-frames")
    .locator('[role="treeitem"][data-id^="e:segments/cam/"]');
  await expect(objects).toHaveCount(2);
  await expect(
    page
      .getByTestId("scene-frames")
      .locator('[role="treeitem"][data-id="g:segments/cam"]'),
  ).toBeVisible();
  await treeRow(page, "bin").click();
  await expect(page.getByTestId("scene-selected-name")).toHaveText("bin");
  await expect(page.getByTestId("scene-selected-parent")).toContainText("on ");
  await expect(
    page.getByTestId("scene-pose").locator('[data-value="x"]'),
  ).toHaveText(/\d\.\d\d$/);
  await page.screenshot({ path: "test-results/scene-segments-tree.png" });
});

test("asks the service again as each answer arrives, no more than ten times a second", async ({
  page,
}) => {
  await openScene(page);
  await expect(line(page)).toHaveAttribute("data-t-ns", /\d/, {
    timeout: 30_000,
  });

  // Every answer drawn in three seconds, counted as it is written.
  const answers = await page.evaluate(async () => {
    const found = document.querySelector(
      '[data-layer="segments"] [data-camera="cam"]',
    );
    if (!found) throw new Error("no line");
    const times = new Set<string>();
    const watching = new MutationObserver(() => {
      const t = found.getAttribute("data-t-ns");
      if (t) times.add(t);
    });
    watching.observe(found, { attributes: true });
    await new Promise((resolve) => setTimeout(resolve, 3000));
    watching.disconnect();
    return times.size;
  });

  expect(answers).toBeGreaterThan(2);
  // Ten a second, and one more for an answer under way when counting started.
  expect(answers).toBeLessThanOrEqual(31);
});

test("finds nothing once turned off, and finds again once a service is chosen", async ({
  page,
}) => {
  await openScene(page);
  await expect(line(page)).toHaveAttribute("data-objects", "2", {
    timeout: 30_000,
  });

  await picker(page).selectOption({ label: "Off" });

  await expect(line(page)).not.toHaveAttribute("data-objects", /./);
  await expect(line(page)).toHaveText(/^cam\s*segmenter\s*Off\s*$/);
  await expect
    .poll(() => binPixels(page), { timeout: 10_000 })
    .toBeLessThan(20);
  await page.screenshot({ path: "test-results/scene-segments-off.png" });

  await picker(page).selectOption("segmenter");

  await expect(line(page)).toHaveAttribute("data-objects", "2", {
    timeout: 30_000,
  });
  await expect
    .poll(() => binPixels(page), { timeout: 10_000 })
    .toBeGreaterThan(200);
});

test("shows what was found by a moment past, as it was kept", async ({
  page,
}) => {
  await openScene(page);
  await expect(line(page)).toHaveAttribute("data-objects", "2", {
    timeout: 30_000,
  });
  // Kept twice a second; three seconds keeps several.
  await page.waitForTimeout(3000);
  const moment = page.getByTestId("scene-moment");

  // A second back along the strip of time.
  await sceneTrack(page).focus();
  await page.keyboard.press("Shift+ArrowLeft");
  await expect(moment).toHaveAttribute("data-live", "false");

  await expect(line(page)).toHaveAttribute("data-objects", "2");
  const at = BigInt((await moment.getAttribute("data-t-ns")) ?? "0");
  await expect.poll(() => foundAt(page)).toBeLessThanOrEqual(at);
  await expect
    .poll(() => binPixels(page), { timeout: 10_000 })
    .toBeGreaterThan(200);
});

test("plays recorded objects back as they were at the moment scrubbed to", async ({
  page,
}) => {
  test.setTimeout(120_000);
  await openScene(page);
  await expect(line(page)).toHaveAttribute("data-objects", "2", {
    timeout: 30_000,
  });
  const recordings = page.getByTestId("recordings");
  await recordings.click();
  await page.getByLabel("Name of the recording").fill("segments run");
  await page.getByRole("button", { name: "Record", exact: true }).click();
  await expect(recordings).toHaveAttribute("data-recording", "named");
  // Back to the scene: objects are found, kept and recorded only while it is live.
  await scenePage(page).click();
  await expect(page.getByTestId("scene-moment")).toHaveAttribute(
    "data-live",
    "true",
  );
  await expect(line(page)).toHaveAttribute("data-objects", "2", {
    timeout: 30_000,
  });
  await page.waitForTimeout(3000);
  // A crate is put in front of the camera.
  configure([bin, bottle, crate]);
  await expect(line(page)).toHaveAttribute("data-objects", "3", {
    timeout: 30_000,
  });
  await page.waitForTimeout(3000);
  await recordings.click();
  await page.getByRole("button", { name: "End recording" }).click();
  await expect(recordings).not.toHaveAttribute("data-recording", "named");
  configure([bin, bottle]);

  await page
    .getByRole("button", { name: "Play back segments run" })
    .first()
    .click();
  await expect(page.getByTestId("playback")).toContainText("Playing back");
  await expect(scenePage(page)).toBeVisible();
  await scenePage(page).click();
  await stepBack(page);
  // A share of the way along the strip of time, which runs over the whole recording.
  const track = await sceneTrack(page).boundingBox();
  if (!track) throw new Error("no strip of time");
  const pointAt = (across: number) =>
    page.mouse.click(
      track.x + track.width * across,
      track.y + track.height / 2,
    );

  // Played back, there is no service to choose.
  await expect(line(page)).toHaveAttribute("data-objects", /\d/, {
    timeout: 30_000,
  });
  await expect(picker(page)).toHaveCount(0);
  await pointAt(0.97);
  await expect(line(page)).toHaveAttribute("data-objects", "3", {
    timeout: 10_000,
  });
  await expect(line(page)).toHaveAttribute("data-labels", "bin,bottle,crate");
  await expect
    .poll(() => binPixels(page), { timeout: 10_000 })
    .toBeGreaterThan(200);
  await page.screenshot({ path: "test-results/scene-segments-playback.png" });

  // Swept from the end back to the start: three objects until the crate was put
  // there, two before, and never three again.
  const seen: string[] = [];
  for (let across = 0.9; across > 0; across -= 0.05) {
    await pointAt(across);
    await page.waitForTimeout(300);
    seen.push(
      (await line(page).getAttribute("data-labels")) ??
        (await line(page).getAttribute("data-problem")) ??
        "",
    );
  }
  const two = seen.indexOf("bin,bottle");
  expect(two, seen.join(" | ")).toBeGreaterThan(0);
  expect(seen.slice(0, two)).toContain("bin,bottle,crate");
  expect(seen.slice(two)).not.toContain("bin,bottle,crate");
});
