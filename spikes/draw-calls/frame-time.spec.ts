import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { drawWithViamsClient } from "./draw-program";
import { frameCount } from "./helpers";

/**
 * What a large cloud a program sends costs the Scene: its draw time with nothing
 * drawn, then with a million points drawn whole by Viam's client, as the scene times
 * each draw when opened with `measure=scene` (waiting for the GPU). Copy into
 * `apps/desktop/e2e/` and run alone, under the end-to-end lock:
 * `pnpm exec playwright test frame-time.spec.ts --workers=1`.
 */

const ENGINE = { url: "ws://127.0.0.1:4790", token: "draw" };

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

async function drawTimes(page: Page) {
  const view = page.getByTestId("scene-view");
  return {
    p50: Number(await view.getAttribute("data-draw-p50")),
    p95: Number(await view.getAttribute("data-draw-p95")),
    calls: Number(await view.getAttribute("data-draw-calls")),
    drawn: Number(await view.getAttribute("data-drawn")),
  };
}

test("frame time with a million points a program drew", async ({ page }) => {
  test.setTimeout(300_000);
  await engine(async (link) => {
    await link.disconnectMachine();
    await link.clearDrawings();
  });
  await page.goto("/?port=4790&token=draw&measure=scene#/");
  await page.getByLabel("Machine address").fill("localhost:18103");
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect.poll(() => frameCount(page), { timeout: 30_000 }).toBeGreaterThan(0);
  const scene = page
    .getByRole("navigation", { name: "Places" })
    .getByRole("link", { name: "Scene", exact: true });
  await scene.click();
  await page.waitForTimeout(15_000);
  const before = await drawTimes(page);

  const started = Date.now();
  drawWithViamsClient(["-parent", "table", "-points", "1000000", "cloud"]);
  const programMs = Date.now() - started;
  const sheet = page.getByTestId("scene-drawn").locator('[data-name="sheet"]');
  await expect(sheet).toHaveAttribute("data-shown", /\d+/, { timeout: 60_000 });
  const shownMs = Date.now() - started;
  const shown = Number(await sheet.getAttribute("data-shown"));
  const view = await page.getByTestId("scene-view").boundingBox();
  await page.waitForTimeout(15_000);
  const after = await drawTimes(page);

  console.log(
    JSON.stringify({ before, after, programMs, shownMs, shown, view }, null, 1),
  );
  await engine((link) => link.clearDrawings());
});
