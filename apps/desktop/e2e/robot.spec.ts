import { expect, type Page, test } from "@playwright/test";
import {
  columnCoverage,
  frameCount,
  plotSignals,
  plots,
  signalOption,
} from "./helpers";

/**
 * The app against a simulated robot rather than 24 identical sine waves: names in a
 * hierarchy, rates from 1 Hz to 1 kHz, steps, and sensors that drop out.
 */

async function openRobot(page: Page) {
  await page.goto("/?port=4781&token=robot#/timeline");
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
}

const search = (page: Page) =>
  page.getByRole("searchbox", { name: "Search signals" });

/**
 * Makes the first plot show `name` and nothing else. Signals are found by searching,
 * as a person would: the list only holds the rows on screen.
 */
async function plotOnly(page: Page, name: string) {
  const [shown] = await plotSignals(page);
  for (const signal of [...shown, name]) {
    await search(page).fill(signal);
    await signalOption(page, signal).click();
  }
  await search(page).fill("");
  await expect.poll(async () => (await plotSignals(page))[0]).toEqual([name]);
}

test.describe("a simulated robot", () => {
  test("finds every reading of one joint by searching for it", async ({
    page,
  }) => {
    await openRobot(page);

    await search(page).fill("joint0");

    // In whatever order the search ranks them.
    await expect(page.getByRole("option")).toHaveCount(4);
    expect((await page.getByRole("option").allTextContents()).sort()).toEqual([
      "arm/joint0/current",
      "arm/joint0/position",
      "arm/joint0/temperature",
      "arm/joint0/velocity",
    ]);
  });

  test("leaves a gap where a sensor dropped out", async ({ page }) => {
    await openRobot(page);
    await plotOnly(page, "lidar/scan_rate");

    await page.getByRole("button", { name: "1 min" }).click();

    // The lidar is silent for 3 s in every 30, so a fifth of a minute is missing
    // twice over: about a tenth of the plot has nothing drawn.
    await expect
      .poll(() => columnCoverage(page, plots(page).first()))
      .toBeGreaterThan(0.85);
    expect(await columnCoverage(page, plots(page).first())).toBeLessThan(0.95);
  });

  test("draws a signal sampled once a second right across a short window", async ({
    page,
  }) => {
    await openRobot(page);
    await plotOnly(page, "battery/voltage");

    // Ten samples in ten seconds, far fewer than pixels: drawn from the samples.
    await expect
      .poll(() => columnCoverage(page, plots(page).first()))
      .toBeGreaterThan(0.95);
  });

  test("reads a step signal at exactly one of its levels", async ({ page }) => {
    await openRobot(page);
    await plotOnly(page, "gripper/state");

    await expect(
      plots(page)
        .first()
        .locator('[data-testid="plot-readout"][data-signal="gripper/state"]'),
    ).toHaveText(/^(0\.00000|1\.00000)$/);
  });
});
