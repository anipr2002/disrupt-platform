import { execFile, execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Locator, type Page, test } from "@playwright/test";
import {
  addPanel,
  BridgeProxy,
  connectBridge,
  recording as demoRecording,
  needsRos,
  openRecording,
} from "./live-helpers";

/**
 * A camera in the 3D panel, through the engine of `playwright.live.config.ts`, on a
 * recording made fresh for the run by `e2e/fixtures/make_camera_recording.py` (ten
 * seconds of a 64 × 48 picture, its left half red and its right half green, and its
 * calibration, in frame `camera` with no `/tf`). Each test opens a copy of its own.
 * Also the 3D panel's click tools: measuring on that recording, and publishing a
 * clicked point or pose to foxglove_bridge on ROS 2, read back with `ros2 topic echo`.
 */

function recording(name: string): string {
  process.env.DISRUPT_E2E_CAMERA_RECORDING ??= mkdtempSync(
    path.join(tmpdir(), "disrupt-e2e-camera-"),
  );
  const folder = process.env.DISRUPT_E2E_CAMERA_RECORDING;
  const made = path.join(folder, "camera.mcap");
  if (!existsSync(made)) {
    execFileSync(
      "uv",
      [
        "run",
        "--with",
        "mcap==1.6.0",
        "python",
        "-I",
        path.join(__dirname, "fixtures", "make_camera_recording.py"),
        made,
      ],
      { stdio: "inherit" },
    );
  }
  const copy = path.join(folder, `${name}.mcap`);
  if (!existsSync(copy)) copyFileSync(made, copy);
  return copy;
}

/** Shows a topic of the 3D panel from its settings, which Foxglove starts hidden. */
async function show(page: Page, topic: string) {
  const name = page.getByRole("button", { name: topic, exact: true });
  const group = page.getByTestId("settings-group").filter({ has: name }).last();
  await name.click();
  const shown = group.getByRole("switch", { name: "Shown" });
  await expect(shown).not.toBeChecked();
  await shown.click();
  await expect(shown).toBeChecked();
}

/** How many of a panel's pixels on screen are near the click tools' indigo. */
async function indigo(page: Page, panel: Locator) {
  const png = (await panel.screenshot()).toString("base64");
  return page.evaluate(async (data) => {
    const blob = await (await fetch(`data:image/png;base64,${data}`)).blob();
    const bitmap = await createImageBitmap(blob);
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
    const context = canvas.getContext("2d");
    if (!context) return 0;
    context.drawImage(bitmap, 0, 0);
    const pixels = context.getImageData(0, 0, bitmap.width, bitmap.height).data;
    let count = 0;
    // indigo-600, #4f46e5
    for (let i = 0; i < pixels.length; i += 4) {
      const [r, g, b] = [pixels[i], pixels[i + 1], pixels[i + 2]];
      if (
        Math.abs(r - 79) < 30 &&
        Math.abs(g - 70) < 30 &&
        Math.abs(b - 229) < 30
      )
        count++;
    }
    return count;
  }, png);
}

/** How many of a panel's pixels on screen are near pure red, and near pure green. */
async function colours(page: Page, panel: Locator) {
  const png = (await panel.screenshot()).toString("base64");
  return page.evaluate(async (data) => {
    const blob = await (await fetch(`data:image/png;base64,${data}`)).blob();
    const bitmap = await createImageBitmap(blob);
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
    const context = canvas.getContext("2d");
    if (!context) return { red: 0, green: 0 };
    context.drawImage(bitmap, 0, 0);
    const pixels = context.getImageData(0, 0, bitmap.width, bitmap.height).data;
    let red = 0;
    let green = 0;
    for (let i = 0; i < pixels.length; i += 4) {
      const [r, g, b] = [pixels[i], pixels[i + 1], pixels[i + 2]];
      if (r > 200 && g < 60 && b < 60) red++;
      if (g > 200 && r < 60 && b < 60) green++;
    }
    return { red, green };
  }, png);
}

test("a 3D panel shows a camera's picture where its calibration places it", async ({
  page,
}) => {
  await openRecording(page, recording("picture"));
  await addPanel(page, "3D");
  const panel = page.getByTestId("three-d-panel");
  await expect(page.getByTestId("three-d-display-frame")).toBeVisible();
  // Hidden until shown, as Foxglove starts a camera's topics.
  expect((await colours(page, panel)).red).toBe(0);

  await page.getByTestId("panel-settings-open").click();
  await show(page, "/camera/image");
  // The calibration that shares the picture's prefix, chosen and kept, as Foxglove does.
  const calibration = page
    .getByTestId("settings-field")
    .and(page.locator(`[data-key='"cameraInfoTopic"']`));
  await expect(calibration.locator("input")).toHaveValue("/camera/camera_info");
  await show(page, "/camera/camera_info");
  await page.keyboard.press("Escape");

  await expect(page.getByTestId("three-d-display-frame")).toContainText(
    "camera",
  );
  await expect
    .poll(async () => (await colours(page, panel)).red, { timeout: 10_000 })
    .toBeGreaterThan(400);
  expect((await colours(page, panel)).green).toBeGreaterThan(400);
  await expect(page.getByTestId("three-d-problems")).toHaveCount(0);
  await page.screenshot({ path: "test-results/live-three-d-camera.png" });
});

test("a 3D panel says when a picture's calibration names a topic that sends none", async ({
  page,
}) => {
  await openRecording(page, recording("no-calibration"));
  await addPanel(page, "3D");
  await page.getByTestId("panel-settings-open").click();
  await show(page, "/camera/image");
  const calibration = page
    .getByTestId("settings-field")
    .and(page.locator(`[data-key='"cameraInfoTopic"']`))
    .locator("input");
  await calibration.fill("/camera/other_info");
  await calibration.press("Enter");
  await page.keyboard.press("Escape");

  await expect(page.getByTestId("three-d-problems")).toContainText(
    "No CameraInfo received on /camera/other_info",
    { timeout: 10_000 },
  );
});

/** The numbers the measurement card shows, by name. */
async function measurement(page: Page) {
  const read = async (name: string) =>
    Number(
      (
        await page
          .getByTestId("three-d-measurement")
          .locator(`[data-value="${name}"]`)
          .textContent()
      )
        ?.replace(/\u2007/g, "")
        .trim(),
    );
  return {
    distance: await read("distance"),
    x: await read("x"),
    y: await read("y"),
    z: await read("z"),
  };
}

test("a 3D panel measures the distance between two points on the ground", async ({
  page,
}) => {
  // The demo recording's `/scan` gives the panel a frame to measure in.
  await openRecording(page, demoRecording("three-d-measure"));
  await addPanel(page, "3D");
  const panel = page.getByTestId("three-d-panel");
  await expect(page.getByTestId("three-d-display-frame")).toBeVisible();
  const canvas = panel.locator("canvas");
  const box = await canvas.boundingBox();
  if (!box) throw new Error("the 3D view is not on screen");

  // M picks the tool from the keyboard, as its tooltip says.
  await canvas.focus();
  await page.keyboard.press("m");
  await expect(page.getByTestId("three-d-measure")).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await expect(page.getByTestId("three-d-tool-hint")).toContainText(
    "first point",
  );
  await page.mouse.click(box.x + box.width * 0.4, box.y + box.height * 0.5);
  await expect(page.getByTestId("three-d-tool-hint")).toContainText(
    "second point",
  );
  await page.mouse.move(box.x + box.width * 0.6, box.y + box.height * 0.6);
  await page.mouse.click(box.x + box.width * 0.6, box.y + box.height * 0.6);

  await expect(page.getByTestId("three-d-tool-hint")).toContainText(
    "measure again",
  );
  const m = await measurement(page);
  expect(m.distance).toBeGreaterThan(0.1);
  expect(m.distance).toBeCloseTo(Math.hypot(m.x, m.y, m.z), 2);
  // On the display frame's ground, as Foxglove measures.
  expect(m.z).toBe(0);
  expect(await indigo(page, panel)).toBeGreaterThan(20);
  await page.screenshot({ path: "test-results/live-three-d-measure.png" });

  // Escape lets go of the tool and its marks.
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("three-d-tool")).toHaveCount(0);
  await expect.poll(() => indigo(page, panel)).toBe(0);
});

/**
 * The next message on `topic` as `ros2 topic echo` prints it in the ROS 2 container,
 * started now so it hears what is published after.
 */
function echoOnce(topic: string, type: string): Promise<string> {
  return new Promise((resolve, reject) => {
    execFile(
      "docker",
      [
        "exec",
        "disrupt-ros-jazzy-1",
        "bash",
        "-lc",
        `source /opt/ros/jazzy/setup.bash && timeout 25 ros2 topic echo --once ${topic} ${type}`,
      ],
      (error, stdout) => (error ? reject(error) : resolve(stdout)),
    );
  });
}

test.describe("on foxglove_bridge", () => {
  needsRos();
  let proxy: BridgeProxy;
  test.beforeEach(async () => {
    proxy = await BridgeProxy.start();
  });
  test.afterEach(async () => {
    await proxy.cut();
  });

  for (const [type, label, schema, clicks] of [
    ["point", "Publish point", "geometry_msgs/msg/PointStamped", 1],
    ["pose", "Publish pose", "geometry_msgs/msg/PoseStamped", 2],
  ] as const) {
    test(`a 3D panel publishes a clicked ${type} in the display frame`, async ({
      page,
    }) => {
      const topic = `/e2e_clicked_${type}_${Date.now()}`;
      await connectBridge(page, proxy.url);
      await addPanel(page, "3D");
      await expect(page.getByTestId("three-d-display-frame")).toContainText(
        "map",
        { timeout: 10_000 },
      );
      // The topic it publishes on, from the Publish settings, as Foxglove keeps it.
      await page.getByTestId("panel-settings-open").click();
      await page.getByRole("button", { name: "Publish", exact: true }).click();
      if (type === "pose") {
        await page
          .getByTestId("settings-field")
          .and(page.locator(`[data-key='"type"']`))
          .getByRole("combobox")
          .click();
        await page.getByRole("option", { name: "A pose", exact: true }).click();
      }
      const field = page
        .getByTestId("settings-field")
        .and(page.locator(`[data-key='"${type}Topic"']`))
        .locator("input");
      await field.fill(topic);
      await field.press("Enter");
      await field.blur();
      await page.keyboard.press("Escape");
      await expect(page.getByTestId("settings-group")).toHaveCount(0);

      const canvas = page.getByTestId("three-d-panel").locator("canvas");
      const box = await canvas.boundingBox();
      if (!box) throw new Error("the 3D view is not on screen");
      await expect(page.getByTestId("three-d-publish")).toHaveText(label);
      const heard = echoOnce(topic, schema);
      // The bridge's subscriber has to be up before anything is published.
      await page.waitForTimeout(3_000);
      await page.getByTestId("three-d-publish").click();
      // The view's centre is its target, the display frame's origin.
      await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
      if (clicks === 2)
        await page.mouse.click(
          box.x + box.width / 2,
          box.y + box.height / 2 - 80,
        );
      await expect(page.getByTestId("three-d-published")).toHaveText(
        `Published a ${type} on ${topic}`,
        { timeout: 10_000 },
      );
      const echoed = await heard;
      expect(echoed).toContain("frame_id: map");
      const x = Number(/x: (-?[\d.e-]+)/.exec(echoed)?.[1]);
      const y = Number(/y: (-?[\d.e-]+)/.exec(echoed)?.[1]);
      expect(Math.abs(x)).toBeLessThan(0.01);
      expect(Math.abs(y)).toBeLessThan(0.01);
      if (type === "pose") expect(echoed).toContain("orientation:");
      // A tool that published lets go, as Foxglove's does.
      await expect(page.getByTestId("three-d-publish")).toHaveAttribute(
        "aria-pressed",
        "false",
      );
    });
  }
});
