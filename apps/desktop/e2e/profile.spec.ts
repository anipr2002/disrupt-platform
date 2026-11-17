import { expect, type Page, test } from "@playwright/test";
import { focusOn, totalSamples } from "../src/lib/charts/flame";
import { DataLink } from "../src/lib/datalink/client";
import { frameCount } from "./helpers";

/**
 * "Where the time goes": a flame graph of the robot's software over the stretch of
 * time on screen, against the simulated robot, whose profiler samples three programs.
 */

async function openRobot(page: Page) {
  await page.goto("/?port=4781&token=robot#/timeline");
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
}

const toggle = (page: Page) => page.getByRole("button", { name: "Profile" });
const panel = (page: Page) =>
  page.getByRole("region", { name: "Where the time goes" });
const block = (page: Page, name: string, depth: number) =>
  panel(page).locator(
    `[data-testid="flame-block"][data-name="${name}"][data-depth="${depth}"]`,
  );

/** What the engine itself says was sampled from `t0Ns` up to `t1Ns`. */
async function engineProfile(t0Ns: bigint, t1Ns: bigint) {
  const link = await DataLink.connect({
    url: "ws://127.0.0.1:4781",
    token: "robot",
  });
  try {
    return await link.profile({ t0Ns, t1Ns });
  } finally {
    link.close();
  }
}

test.describe("where the time goes", () => {
  test("opens under the plots with one block per program", async ({ page }) => {
    await openRobot(page);

    await toggle(page).click();

    await expect(toggle(page)).toHaveAttribute("aria-pressed", "true");
    for (const program of ["viam-server", "camera", "disrupt-module"]) {
      await expect(block(page, program, 1)).toBeVisible();
    }
  });

  test("counts exactly what was sampled while the window on screen ran", async ({
    page,
  }) => {
    await openRobot(page);
    await page.getByTestId("trace-view").focus();
    // Paused, so the window on screen, and with it the profile, holds still.
    await page.keyboard.press("ArrowLeft");
    await toggle(page).click();
    await expect(block(page, "viam-server", 1)).toBeVisible();

    const shown = await panel(page).evaluate((node) => ({
      t0: node.getAttribute("data-t0-ns") ?? "",
      t1: node.getAttribute("data-t1-ns") ?? "",
      server:
        node
          .querySelector('[data-name="viam-server"][data-depth="1"]')
          ?.getAttribute("data-samples") ?? "",
    }));
    const root = await engineProfile(BigInt(shown.t0), BigInt(shown.t1));

    expect(Number(shown.server)).toBe(
      totalSamples(focusOn(root, ["viam-server"]).node),
    );
  });

  test("says what a block is when the pointer is on it", async ({ page }) => {
    await openRobot(page);
    await toggle(page).click();

    await block(page, "viam-server", 1).hover();

    await expect(panel(page).getByTestId("flame-details")).toHaveText(
      /^viam-server: [\d,]+ samples, \d+(\.\d)? % of this window$/,
    );
  });

  test("zooms into a call when it is clicked", async ({ page }) => {
    await openRobot(page);
    await toggle(page).click();

    await block(page, "camera", 1).click();

    // The call now fills the width as the top row, with what it called below.
    await expect(block(page, "camera", 0)).toBeVisible();
    await expect(block(page, "camera.Loop", 1)).toBeVisible();
    await expect(block(page, "viam-server", 1)).toHaveCount(0);
    await expect(
      panel(page).getByRole("navigation", { name: "Zoom" }).getByRole("button"),
    ).toHaveText(["all", "camera"]);
  });

  test("zooms back out from the trail above it", async ({ page }) => {
    await openRobot(page);
    await toggle(page).click();
    await block(page, "camera", 1).click();

    await panel(page)
      .getByRole("navigation", { name: "Zoom" })
      .getByRole("button", { name: "all" })
      .click();

    await expect(block(page, "viam-server", 1)).toBeVisible();
  });

  test("closes when pressed again", async ({ page }) => {
    await openRobot(page);
    await toggle(page).click();

    await toggle(page).click();

    await expect(panel(page)).toBeHidden();
  });

  test("says so when nothing was sampled", async ({ page }) => {
    // The plain sine waves come with no profiler.
    await page.goto("/#/timeline");
    await expect.poll(() => frameCount(page)).toBeGreaterThan(0);

    await toggle(page).click();

    await expect(
      panel(page).getByText("Nothing was sampled in this stretch of time."),
    ).toBeVisible();
  });
});
