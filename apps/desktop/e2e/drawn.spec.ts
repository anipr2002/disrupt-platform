import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { drawWithViamsClient } from "./draw-program";
import { frameCount } from "./helpers";

/**
 * What a program draws with Viam's own visualizer client, in the Scene. Through an
 * engine these tests have to themselves (`?port=4790&token=draw`), which takes draw
 * calls on port 13030, and a real viam-server (`fixtures/draw-machine.json`) with a
 * table 300 mm along x and 200 mm along y, turned a quarter about z, the one part with
 * a frame, and a sensor, so the plots have something to show.
 */

const ENGINE = { url: "ws://127.0.0.1:4790", token: "draw" };
const TABLE_MACHINE = "localhost:18103";
/** The fake machine most tests share, whose configuration gives no part a frame. */
const FRAMELESS_MACHINE = "localhost:18080";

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
  await engine(async (link) => {
    await link.disconnectMachine();
    await link.clearDrawings();
  });
  await page.goto("/?port=4790&token=draw&viam=1#/");
  await page.evaluate(() => localStorage.clear());
  await page.reload();
});

test.afterAll(async () => {
  await engine(async (link) => {
    await link.clearDrawings();
    await link.disconnectMachine();
  });
});

const scenePage = (page: Page) =>
  page
    .getByRole("navigation", { name: "Places" })
    .getByRole("link", { name: "Scene", exact: true });

const drawnList = (page: Page) => page.getByTestId("scene-drawn");
const row = (page: Page, name: string) =>
  drawnList(page).locator(`[data-name="${name}"]`);

async function connect(page: Page, address: string) {
  // The home screen opens on a ROS bridge; this machine is a viam-server.
  await page.getByTestId("connect-viam").click();
  await page.getByLabel("Machine address").fill(address);
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect
    .poll(() => frameCount(page), { timeout: 30_000 })
    .toBeGreaterThan(0);
}

async function openScene(page: Page) {
  await expect(scenePage(page)).toBeVisible({ timeout: 30_000 });
  await scenePage(page).click();
  await expect(page.getByTestId("scene")).toBeVisible();
}

/**
 * How many pixels of the scene's canvas are the drawn box's magenta, which nothing
 * else in the scene is: drawn, not merely listed.
 */
async function magentaPixels(page: Page) {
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
    let magenta = 0;
    for (let i = 0; i < data.length; i += 4) {
      if (data[i] > 120 && data[i + 2] > 120 && data[i + 1] < 70) magenta++;
    }
    return magenta;
  }, png.toString("base64"));
}

test("draws what a program drew with Viam's client in its parent frame, and clears it", async ({
  page,
}) => {
  await connect(page, TABLE_MACHINE);
  await openScene(page);

  const printed = drawWithViamsClient([
    "-parent",
    "table",
    "box",
    "cloud",
    "line",
  ]);
  expect(printed).toMatch(/^box [0-9a-f]{32}$/m);

  await expect(drawnList(page)).toContainText("3 drawn by programs");
  await expect(row(page, "bench box")).toContainText("box");
  await expect(row(page, "sheet")).toContainText("1,000 points");
  await expect(row(page, "path")).toContainText("line");
  // The box is centred 100 mm along the table's x and 50 mm up; the table is turned a
  // quarter about z, so that is along the world's y from where the table is.
  await expect(row(page, "bench box")).toHaveAttribute(
    "data-world",
    "300.0 300.0 50.0",
  );
  await expect(row(page, "sheet")).toHaveAttribute("data-shown", "1000");
  await expect
    .poll(() => magentaPixels(page), { timeout: 10_000 })
    .toBeGreaterThan(500);
  await page.screenshot({ path: "test-results/scene-drawn.png" });

  await drawnList(page).getByRole("button", { name: "Clear" }).click();

  await expect(drawnList(page)).toBeEmpty();
  await expect.poll(() => magentaPixels(page)).toBe(0);
  await expect(
    engine((link) => link.drawings()).then((d) => d.count),
  ).resolves.toBe(0);
});

test("says when a program drew in a frame the machine does not have, and puts it in the world", async ({
  page,
}) => {
  await connect(page, TABLE_MACHINE);
  await openScene(page);

  drawWithViamsClient(["-parent", "gripper", "box"]);

  await expect(row(page, "bench box")).toContainText(
    "in the world: no frame gripper",
  );
  await expect(row(page, "bench box")).toHaveAttribute(
    "data-world",
    "100.0 0.0 50.0",
  );
});

test("offers a Scene for a machine with no frames once a program draws", async ({
  page,
}) => {
  await connect(page, FRAMELESS_MACHINE);
  await expect(page.getByTestId("trace-view")).toBeVisible();
  await expect(scenePage(page)).toHaveCount(0);

  drawWithViamsClient(["box"]);

  await openScene(page);
  await expect(drawnList(page)).toContainText("1 drawn by a program");
  await expect
    .poll(() => magentaPixels(page), { timeout: 10_000 })
    .toBeGreaterThan(500);
});
