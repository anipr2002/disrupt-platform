import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { addPanel, recording as demo, openRecording } from "./live-helpers";

/**
 * The 2D Plot panel, through the engine of `playwright.live.config.ts`, on a recording
 * made fresh for the run by `e2e/fixtures/make_plot2d_recording.py` (five messages a
 * second apart, each a red line `planned`, three `cones` and a square `zone`). Each
 * test opens a copy of its own.
 */

function recording(name: string): string {
  process.env.DISRUPT_E2E_PLOT2D_RECORDING ??= mkdtempSync(
    path.join(tmpdir(), "disrupt-e2e-plot2d-"),
  );
  const folder = process.env.DISRUPT_E2E_PLOT2D_RECORDING;
  const made = path.join(folder, "plot2d.mcap");
  if (!existsSync(made)) {
    execFileSync(
      "uv",
      [
        "run",
        "--with",
        "mcap==1.6.0",
        "python",
        "-I",
        path.join(__dirname, "fixtures", "make_plot2d_recording.py"),
        made,
      ],
      { stdio: "inherit" },
    );
  }
  const copy = path.join(folder, `${name}.mcap`);
  if (!existsSync(copy)) copyFileSync(made, copy);
  return copy;
}

/** How many of the canvas's pixels are nearly pure red: the line `planned`. */
const redPixels = (page: Page) =>
  page.getByTestId("two-dimensional-plot-canvas").evaluate((canvas) => {
    const c = canvas as HTMLCanvasElement;
    const g = c.getContext("2d");
    if (!g) return 0;
    const pixels = g.getImageData(0, 0, c.width, c.height).data;
    let count = 0;
    for (let i = 0; i < pixels.length; i += 4)
      if (pixels[i] > 200 && pixels[i + 1] < 60 && pixels[i + 2] < 60) count++;
    return count;
  });

test("a 2D Plot draws a message's lines, points and polygons, zooms and resets", async ({
  page,
}) => {
  await openRecording(page, recording("draw"));
  const play = page.getByTestId("play");
  if ((await play.getAttribute("aria-label")) === "Pause") await play.click();
  await page.getByTestId("playback-track").focus();
  await page.keyboard.press("End");

  await addPanel(page, "TwoDimensionalPlot");
  const field = page.getByTestId("path-start").getByTestId("path-field");
  await field.fill("/plot2d");
  await field.press("Enter");

  const panel = page.getByTestId("two-dimensional-plot");
  await expect(panel.getByText("Path", { exact: true })).toBeVisible();
  await expect(panel.getByRole("list", { name: "Series" })).toHaveText(
    /planned\s*cones\s*zone/,
  );
  await expect(panel.getByText("y (m)")).toBeVisible();
  await expect(panel.getByText("x (m)")).toBeVisible();
  await expect.poll(() => redPixels(page)).toBeGreaterThan(100);

  // The cone at (5, 2): its place on the canvas, from the axes' own ranges.
  const canvas = page.getByTestId("two-dimensional-plot-canvas");
  const box = await canvas.boundingBox();
  if (!box) throw new Error("no canvas");
  // The axes pad the data's 0 to 10 by 5% each side; the area is inset 52, 12, 14, 26.
  const w = box.width - 52 - 12;
  const h = box.height - 14 - 26;
  const at = (x: number, y: number) => ({
    x: box.x + 52 + ((x + 0.5) / 11) * w,
    y: box.y + 14 + h - ((y + 0.5) / 11) * h,
  });
  const cone = at(5, 2);
  await page.mouse.move(cone.x, cone.y);
  await expect(page.getByTestId("two-dimensional-plot-readout")).toHaveText(
    "cones  5, 2",
  );
  await page.screenshot({ path: "test-results/two-dimensional-plot.png" });

  const readout = page.getByTestId("two-dimensional-plot-readout");
  const reset = panel.getByRole("button", { name: "Reset view" });
  await expect(reset).toHaveCount(0);
  const before = await redPixels(page);
  await page.mouse.wheel(0, -400);
  await expect(reset).toBeVisible();
  // Zoomed in about the pointer: the cone under it stays put, and the cone at (8, 8)
  // has moved away from where it was drawn.
  await page.mouse.move(cone.x + 1, cone.y);
  await page.mouse.move(cone.x, cone.y);
  await expect(readout).toHaveText("cones  5, 2");
  const far = at(8, 8);
  await page.mouse.move(far.x, far.y);
  await expect(readout).not.toHaveText("cones  8, 8");
  await reset.click();
  await expect(reset).toHaveCount(0);
  await page.mouse.move(far.x + 1, far.y);
  await page.mouse.move(far.x, far.y);
  await expect(readout).toHaveText("cones  8, 8");
  await expect
    .poll(async () => Math.abs((await redPixels(page)) - before))
    .toBeLessThan(before * 0.1);
});

test("two recordings opened at once play as one, with the topics of both", async ({
  page,
}) => {
  // One path a line, as the home screen's field takes them and the dialog hands them.
  await openRecording(
    page,
    `${demo("together-demo")}\n${recording("together-plot")}`,
  );
  await expect(
    page.getByText("together-demo.mcap and 1 more").first(),
  ).toBeVisible();
  const topics = page.getByTestId("bridge-topics");
  await expect(
    topics.locator('[data-testid="topic-row"][data-topic="/demo/sine"]'),
  ).toBeVisible();
  await expect(
    topics.locator('[data-testid="topic-row"][data-topic="/plot2d"]'),
  ).toBeVisible();

  // Both files start at the same moment, so the playback runs as long as the longer.
  await expect(page.getByTestId("playback-bar")).toContainText("20.000 s");
  const play = page.getByTestId("play");
  if ((await play.getAttribute("aria-label")) === "Pause") await play.click();
  await page.getByTestId("playback-track").focus();
  await page.keyboard.press("End");
  await addPanel(page, "TwoDimensionalPlot");
  const field = page.getByTestId("path-start").getByTestId("path-field");
  await field.fill("/plot2d");
  await field.press("Enter");
  await expect(
    page
      .getByTestId("two-dimensional-plot")
      .getByRole("list", { name: "Series" }),
  ).toHaveText(/planned\s*cones\s*zone/);
  await expect.poll(() => redPixels(page)).toBeGreaterThan(100);
  await page.screenshot({ path: "test-results/two-recordings.png" });
});
