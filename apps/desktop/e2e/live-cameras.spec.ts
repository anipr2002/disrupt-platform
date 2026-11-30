import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { addPanel, openRecording } from "./live-helpers";

/**
 * A camera in the 3D panel, through the engine of `playwright.live.config.ts`, on a
 * recording made fresh for the run by `e2e/fixtures/make_camera_recording.py` (ten
 * seconds of a 64 × 48 picture, its left half red and its right half green, and its
 * calibration, in frame `camera` with no `/tf`). Each test opens a copy of its own.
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
