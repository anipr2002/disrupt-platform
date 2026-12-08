import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { frameCount, sceneTrack } from "./helpers";

/**
 * A camera's point cloud in the Scene, against a real viam-server
 * (`fixtures/points-machine.json`) with its fake camera at its own size, 1280 × 720,
 * which gives 921,600 points, placed by a frame a metre above the world; and a small
 * fake camera with no frame. Through an engine these tests have to themselves, which
 * keeps and records the clouds shown.
 */

const ENGINE = { url: "ws://127.0.0.1:4787", token: "points" };
const MACHINE = "localhost:18094";
const WHOLE = 1280 * 720;

test.describe.configure({ mode: "serial" });

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

test.beforeEach(async ({ page }) => {
  await engine((link) => link.disconnectMachine());
  await page.goto("/?port=4787&token=points&viam=1#/");
  await page.evaluate(() => localStorage.clear());
  await page.reload();
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine());
});

const scenePage = (page: Page) =>
  page
    .getByRole("navigation", { name: "Places" })
    .getByRole("link", { name: "Scene", exact: true });

/** The line under the scene about `camera`'s cloud. */
const line = (page: Page, camera: string) =>
  page.locator(`[data-layer="point-clouds"] [data-camera="${camera}"]`);

const shownOf = async (page: Page, camera: string) =>
  Number((await line(page, camera).getAttribute("data-shown")) ?? "0");

const takenAt = async (page: Page, camera: string) =>
  BigInt((await line(page, camera).getAttribute("data-t-ns")) ?? "0");

/** Connects to the machine and opens its Scene page. */
async function openScene(page: Page) {
  // The home screen opens on a ROS bridge; this machine is a viam-server.
  await page.getByTestId("connect-viam").click();
  await page.getByLabel("Machine address").fill(MACHINE);
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect
    .poll(() => frameCount(page), { timeout: 30_000 })
    .toBeGreaterThan(0);
  await expect(scenePage(page)).toBeVisible({ timeout: 30_000 });
  await scenePage(page).click();
  await expect(page.getByTestId("scene")).toBeVisible();
}

/**
 * How many pixels of the scene's canvas are the fake camera's yellow end, which
 * nothing else in the scene is: points drawn, not merely received.
 */
async function yellowPixels(page: Page) {
  const png = await page.getByTestId("scene-canvas").screenshot();
  return page.evaluate(async (base64) => {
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
    let yellow = 0;
    for (let i = 0; i < data.length; i += 4) {
      if (data[i] > 180 && data[i + 1] > 160 && data[i + 2] < 90) yellow++;
    }
    return yellow;
  }, png.toString("base64"));
}

test("draws a camera's cloud where its frame is, thinned to what the view can show", async ({
  page,
}) => {
  await openScene(page);
  const cam1 = line(page, "cam1");

  await expect(cam1).toContainText("of 921,600 points", { timeout: 30_000 });
  await expect(cam1).toContainText(/\d\d:\d\d:\d\d\.\d{3}/);
  const view = await page.getByTestId("scene-view").boundingBox();
  if (!view) throw new Error("no scene");
  // Two cameras share the view, a point for every 2 × 2 pixels; the engine sends more
  // than half of a share.
  const share = Math.floor((view.width * view.height) / 4 / 2);
  const shown = await shownOf(page, "cam1");
  expect(shown).toBeLessThanOrEqual(Math.min(share, WHOLE));
  expect(shown).toBeGreaterThan(Math.min(share, WHOLE) / 2);
  await expect
    .poll(() => yellowPixels(page), { timeout: 10_000 })
    .toBeGreaterThan(500);
  await page.screenshot({ path: "test-results/scene-point-cloud.png" });
});

test("asks the camera again as each cloud arrives, while live", async ({
  page,
}) => {
  await openScene(page);
  await expect(line(page, "cam1")).toHaveAttribute("data-t-ns", /\d/, {
    timeout: 30_000,
  });
  const first = await takenAt(page, "cam1");

  await expect
    .poll(() => takenAt(page, "cam1"), { timeout: 10_000 })
    .toBeGreaterThan(first);
});

test("says a camera with no frame cannot be placed", async ({ page }) => {
  await openScene(page);

  await expect(line(page, "wrist")).toHaveText(
    "wrist has no frame, so its points cannot be placed.",
    { timeout: 30_000 },
  );
});

test("shows the cloud kept at a moment past, as it was kept", async ({
  page,
}) => {
  await openScene(page);
  await expect(line(page, "cam1")).toContainText("of 921,600 points", {
    timeout: 30_000,
  });
  // Clouds are kept twice a second; three seconds keeps several.
  await page.waitForTimeout(3000);
  const moment = page.getByTestId("scene-moment");

  // A second back along the strip of time.
  await sceneTrack(page).focus();
  await page.keyboard.press("Shift+ArrowLeft");
  await expect(moment).toHaveAttribute("data-live", "false");

  const cam1 = line(page, "cam1");
  // Kept thinned to 50,000 points at most, so all of it fits the view: no "of".
  await expect(cam1).toContainText(/^cam1[\d,\s]+points/);
  await expect(cam1).not.toContainText(" of ");
  const at = BigInt((await moment.getAttribute("data-t-ns")) ?? "0");
  expect(await takenAt(page, "cam1")).toBeLessThanOrEqual(at);
  expect(await shownOf(page, "cam1")).toBeLessThanOrEqual(50_000);
  await expect
    .poll(() => yellowPixels(page), { timeout: 10_000 })
    .toBeGreaterThan(100);
});

test("plays a recorded cloud back where the camera was", async ({ page }) => {
  await openScene(page);
  await expect(line(page, "cam1")).toContainText("of 921,600 points", {
    timeout: 30_000,
  });
  const recordings = page.getByTestId("recordings");
  await recordings.click();
  await page.getByLabel("Name of the recording").fill("cloud run");
  await page.getByRole("button", { name: "Record", exact: true }).click();
  await expect(recordings).toHaveAttribute("data-recording", "named");
  // Back to the scene: a cloud is taken, kept and recorded only while it is shown live.
  await scenePage(page).click();
  await expect(page.getByTestId("scene-moment")).toHaveAttribute(
    "data-live",
    "true",
  );
  await expect(line(page, "cam1")).toContainText("of 921,600 points", {
    timeout: 30_000,
  });
  await page.waitForTimeout(2000);
  await recordings.click();
  await page.getByRole("button", { name: "End recording" }).click();
  await expect(recordings).not.toHaveAttribute("data-recording", "named");

  await page
    .getByRole("button", { name: "Play back cloud run" })
    .first()
    .click();
  await expect(page.getByTestId("playback")).toContainText("Playing back");
  await expect(scenePage(page)).toBeVisible();
  await scenePage(page).click();

  const cam1 = line(page, "cam1");
  await expect(cam1).toContainText(/^cam1[\d,\s]+points/, { timeout: 30_000 });
  expect(await shownOf(page, "cam1")).toBeLessThanOrEqual(50_000);
  await expect
    .poll(() => yellowPixels(page), { timeout: 10_000 })
    .toBeGreaterThan(100);
  await page.screenshot({
    path: "test-results/scene-point-cloud-playback.png",
  });
});
