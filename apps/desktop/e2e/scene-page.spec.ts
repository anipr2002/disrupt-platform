import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import viam from "../src/lib/scene/fixtures/scene-machine.poses.json";
import { fixed } from "../src/lib/scene/pose-text";
import { draw, marker, removal } from "./draw-calls";
import { frameRow, sceneAt, treeRow } from "./helpers";

/**
 * The Scene page's own parts: the World tree, the toolbar, measuring, the inspector,
 * the strip of time and the transform gizmo. Against a real viam-server with a fake
 * UR5e on a table, a gripper, a camera, a ball and a fake world state store
 * (`fixtures/scene-page-machine.json`, on 18111), through an engine these tests have
 * to themselves (`?port=4796&token=scene-page`), which takes draw calls on 13032.
 */

const ENGINE = { url: "ws://127.0.0.1:4796", token: "scene-page" };
const PAGE = "/?port=4796&token=scene-page&viam=1";
const MACHINE = "localhost:18111";
const DRAW_PORT = 13032;

test.describe.configure({ mode: "serial" });

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

const [atZero] = viam.cases;

test.beforeEach(async ({ page }) => {
  await engine(async (link) => {
    const now = await link.machine();
    if (now.address !== MACHINE || now.state !== "connected")
      await link.connectMachine(MACHINE);
    await expect
      .poll(async () => (await link.machine()).state, { timeout: 30_000 })
      .toBe("connected");
    await link.control("arm1", { do: "arm_joints", positions: atZero.joints });
  });
  await page.goto(`${PAGE}#/`);
  await page.evaluate(() => localStorage.clear());
  await page.goto(`${PAGE}#/scene`);
  // three.js is fetched the first time the page is shown, which takes a while on a
  // busy computer.
  await expect(page.getByTestId("scene")).toBeVisible({ timeout: 30_000 });
  await expect(treeRow(page, "gripper1")).toBeVisible({ timeout: 30_000 });
});

test.afterAll(async () => {
  await engine(async (link) => {
    await link.clearDrawings();
    await link.disconnectMachine();
  });
});

const tree = (page: Page) => page.getByTestId("scene-frames");
const value = (page: Page, list: string, name: string) =>
  page.getByTestId(list).locator(`[data-value="${name}"]`);
const tool = (page: Page, name: string) =>
  page.getByTestId("scene-toolbar").locator(`[data-tool="${name}"]`);

/**
 * How many pixels of the scene's canvas are drawn darker than its quiet grid: shapes,
 * edges and axes, but not the white ground or the grid's lines.
 */
async function inkedPixels(page: Page): Promise<number> {
  const png = await page.getByTestId("scene-canvas").screenshot();
  return page.evaluate(async (base64) => {
    const image = new Image();
    image.src = `data:image/png;base64,${base64}`;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = image.width;
    canvas.height = image.height;
    const context = canvas.getContext("2d");
    if (!context) return 0;
    context.drawImage(image, 0, 0);
    const { data } = context.getImageData(0, 0, image.width, image.height);
    let inked = 0;
    for (let i = 0; i < data.length; i += 4) {
      const light = 0.3 * data[i] + 0.59 * data[i + 1] + 0.11 * data[i + 2];
      if (light < 205) inked += 1;
    }
    return inked;
  }, png.toString("base64"));
}

test("lists shapes, reported obstacles and drawings in the World tree, and hides them", async ({
  page,
}) => {
  await draw(
    DRAW_PORT,
    "AddEntity",
    marker("crate", 7, { x: 300, y: 300, z: 100, box: [120, 120, 120] }),
  );

  // The arm's links under it, the store's four obstacles, and what was drawn.
  await expect(
    tree(page).locator('[role="treeitem"][data-id^="s:arm1|"]'),
  ).not.toHaveCount(0);
  await expect(treeRow(page, "Reported obstacles")).toBeVisible({
    timeout: 15_000,
  });
  await expect(
    tree(page).locator('[role="treeitem"][data-id^="e:reported-obstacles/"]'),
  ).toHaveCount(4);
  await expect(treeRow(page, "crate")).toBeVisible({ timeout: 15_000 });
  await expect(treeRow(page, "crate")).toContainText("box");
  await page.screenshot({ path: "test-results/scene-page-tree.png" });

  // Hiding the table hides what stands on it too, and the view draws less.
  const before = await inkedPixels(page);
  await treeRow(page, "table").hover();
  await page.getByRole("button", { name: "Hide table", exact: true }).click();
  await expect(treeRow(page, "table")).toHaveAttribute("data-hidden", "true");
  await expect(treeRow(page, "gripper1")).toHaveAttribute(
    "data-hidden",
    "true",
  );
  await expect(frameRow(page, "cam1")).toHaveAttribute("data-hidden", "false");
  await expect.poll(() => inkedPixels(page)).toBeLessThan(before * 0.8);

  // And shown again.
  await page.getByRole("button", { name: "Show table", exact: true }).click();
  await expect(treeRow(page, "gripper1")).toHaveAttribute(
    "data-hidden",
    "false",
  );
  await expect.poll(() => inkedPixels(page)).toBeGreaterThan(before * 0.9);

  // A drawn thing taken away leaves the tree.
  await draw(DRAW_PORT, "RemoveEntity", removal(7));
  await expect(treeRow(page, "crate")).toHaveCount(0, { timeout: 15_000 });
});

test("moves through the tree from the keyboard, and selects what is clicked in the view", async ({
  page,
}) => {
  await tree(page).focus();
  await page.keyboard.press("Home");
  await expect(frameRow(page, "world")).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await page.keyboard.press("ArrowDown");
  await expect(frameRow(page, "cam1")).toHaveAttribute("aria-selected", "true");
  await expect(page.getByTestId("scene-selected-name")).toHaveText("cam1");

  // Down to the arm, folded and unfolded.
  await treeRow(page, "arm1").click();
  await tree(page).focus();
  await page.keyboard.press("ArrowLeft");
  await expect(treeRow(page, "arm1")).toHaveAttribute("aria-expanded", "false");
  await expect(treeRow(page, "gripper1")).toHaveCount(0);
  await page.keyboard.press("ArrowRight");
  await expect(treeRow(page, "gripper1")).toBeVisible();
  // H hides what is selected, and shows it again.
  await page.keyboard.press("h");
  await expect(treeRow(page, "arm1")).toHaveAttribute("data-hidden", "true");
  await page.keyboard.press("h");
  await expect(treeRow(page, "arm1")).toHaveAttribute("data-hidden", "false");

  // Clicking the table in the view selects it in the tree.
  const view = page.getByTestId("scene-view");
  const box = await view.boundingBox();
  if (!box) throw new Error("no view");
  for (let y = box.height * 0.5; y < box.height * 0.95; y += 15) {
    await view.click({ position: { x: box.width / 2, y } });
    const picked = await page
      .getByTestId("scene-selected-name")
      .textContent()
      .catch(() => null);
    if (picked === "table") break;
  }
  await expect(treeRow(page, "table")).toHaveAttribute("aria-selected", "true");
  // Escape lets go of it.
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("scene-selected")).toHaveCount(0);
});

test("picks each tool by its key, which its tooltip says", async ({ page }) => {
  await tree(page).focus();
  for (const [name, key] of [
    ["measure", "m"],
    ["translate", "t"],
    ["rotate", "r"],
    ["select", "v"],
  ]) {
    await page.keyboard.press(key);
    await expect(tool(page, name)).toHaveAttribute("aria-pressed", "true");
    await expect(tool(page, name)).toHaveAttribute(
      "title",
      new RegExp(`\\(${key.toUpperCase()}\\)$`),
    );
  }
  await expect(page.getByTestId("scene")).toHaveAttribute(
    "data-tool",
    "select",
  );

  // Axes and grid go and come back.
  await page.keyboard.press("a");
  await expect(page.getByTestId("scene-axes")).toHaveAttribute(
    "aria-pressed",
    "false",
  );
  await page.keyboard.press("g");
  await expect(page.getByTestId("scene-grid")).toHaveAttribute(
    "aria-pressed",
    "false",
  );
  await page.screenshot({ path: "test-results/scene-page-bare.png" });
  await page.keyboard.press("a");
  await page.keyboard.press("g");
  await expect(page.getByTestId("scene-grid")).toHaveAttribute(
    "aria-pressed",
    "true",
  );

  // The tree goes, so the view takes the whole page, and comes back.
  const wide = async () =>
    (await page.getByTestId("scene-view").boundingBox())?.width ?? 0;
  const narrow = await wide();
  await page.keyboard.press("Meta+b");
  await expect.poll(wide).toBeGreaterThan(narrow + 200);
  await page.keyboard.press("Meta+b");
  await expect.poll(wide).toBeCloseTo(narrow, 0);
});

test("measures between two frames, along the world's axes or the first's own", async ({
  page,
}) => {
  await tree(page).focus();
  await page.keyboard.press("m");
  await treeRow(page, "table").click();
  await expect(page.getByTestId("scene-distance-row")).toContainText(
    "Pick a second frame or shape",
  );
  await treeRow(page, "ball").click();

  // The ball sits 100, 100 and 70 mm from the table's origin, along the table's axes.
  const measured = page.getByTestId("scene-distance-row");
  await expect(measured).toContainText("table to ball");
  await expect(page.getByTestId("scene-distance")).toHaveText(
    fixed(Math.hypot(100, 100, 70), 2),
  );
  // In the world, the table is turned 0.3 rad about z.
  const turned = 100 * Math.cos(0.3) - 100 * Math.sin(0.3);
  await expect(value(page, "scene-measure", "Δx")).toHaveText(fixed(turned, 2));
  await page.keyboard.press("l");
  await expect(value(page, "scene-measure", "Δx")).toHaveText("100.00");
  await expect(value(page, "scene-measure", "Δy")).toHaveText("100.00");
  await expect(value(page, "scene-measure", "Δz")).toHaveText("70.00");
  await page.screenshot({ path: "test-results/scene-page-measure.png" });

  // A third pick starts again; a shape of the arm can be measured to as well.
  await frameRow(page, "cam1").click();
  const link = tree(page).locator('[role="treeitem"][data-id^="s:arm1|"]');
  await link.first().click();
  await expect(page.getByTestId("scene-distance")).toHaveText(/^\d+\.\d\d$/);
  await expect(measured).toContainText("cam1 to");
});

test("inspects a frame's exact pose in the world and in its parent, with its shape", async ({
  page,
}) => {
  await treeRow(page, "ball").click();
  const card = page.getByTestId("scene-selected");
  await expect(page.getByTestId("scene-selected-name")).toHaveText("ball");
  await expect(page.getByTestId("scene-selected-parent")).toHaveText(
    "on table",
  );
  await expect(page.getByTestId("scene-selected-shape")).toHaveText(
    "sphere, radius 50 mm",
  );
  await expect(card).toContainText("In the world");
  await expect(value(page, "scene-pose", "x")).toHaveText(
    fixed(atZero.poses.ball.x, 2),
  );
  await expect(value(page, "scene-pose", "y")).toHaveText(
    fixed(atZero.poses.ball.y, 2),
  );

  // In the table's frame, as its configuration places it.
  await page.getByTestId("scene-readout").click();
  await expect(card).toContainText("In table");
  await expect(value(page, "scene-pose", "x")).toHaveText("100.00");
  await expect(value(page, "scene-pose", "y")).toHaveText("100.00");
  await expect(value(page, "scene-pose", "z")).toHaveText("70.00");
  await expect(value(page, "scene-pose", "theta")).toHaveText("0.00");
  await page.screenshot({ path: "test-results/scene-page-inspector.png" });
});

test("proposes a pose with the gizmo, snapped if asked, and saves nothing", async ({
  page,
}) => {
  await treeRow(page, "ball").click();
  await tree(page).focus();
  // The ball in the middle of the view, clear of the card at its right.
  await page.keyboard.press("f");
  await page.keyboard.press("t");
  const view = page.getByTestId("scene-view");
  await expect(view).toHaveAttribute("data-gizmo", /handles/);
  const x = await value(page, "scene-pose", "x").textContent();

  /** Drags the x arrow outwards by `pixels` along it on screen. */
  const dragX = async (pixels: number) => {
    const { at, handles } = JSON.parse(
      (await view.getAttribute("data-gizmo")) ?? "{}",
    ) as { at: [number, number]; handles: Array<[number, number] | null> };
    const end = handles[0];
    if (!end) throw new Error("the x arrow is off screen");
    // Grabbed partway along its shaft.
    const tip = [
      at[0] + (end[0] - at[0]) * 0.6,
      at[1] + (end[1] - at[1]) * 0.6,
    ];
    const box = await view.boundingBox();
    if (!box) throw new Error("no view");
    const length = Math.hypot(end[0] - at[0], end[1] - at[1]);
    const [dx, dy] = [(end[0] - at[0]) / length, (end[1] - at[1]) / length];
    await page.mouse.move(box.x + tip[0], box.y + tip[1]);
    await page.mouse.down();
    for (let step = 1; step <= 8; step++) {
      await page.mouse.move(
        box.x + tip[0] + (dx * pixels * step) / 8,
        box.y + tip[1] + (dy * pixels * step) / 8,
      );
    }
    await page.mouse.up();
  };

  await dragX(60);
  const proposed = page.getByTestId("scene-proposed");
  await expect(proposed).toHaveAttribute("data-proposed", "true");
  // Moved along x only, in the world; where the ball is has not changed.
  const proposedX = Number(
    (await value(page, "scene-proposed-pose", "x").textContent())?.replace(
      "−",
      "-",
    ),
  );
  expect(proposedX).toBeGreaterThan(Number(x?.replace("−", "-")) + 1);
  await expect(value(page, "scene-proposed-pose", "y")).toHaveText(
    fixed(atZero.poses.ball.y, 2),
  );
  await expect(value(page, "scene-proposed-pose", "z")).toHaveText(
    fixed(atZero.poses.ball.z, 2),
  );
  await expect(value(page, "scene-pose", "x")).toHaveText(x ?? "");
  await page.screenshot({ path: "test-results/scene-page-gizmo.png" });

  // Snapped, it lands on whole centimetres of the world's x.
  await page.keyboard.press("Escape");
  await expect(proposed).toHaveAttribute("data-proposed", "false");
  await page.getByTestId("scene-snap").click();
  await dragX(60);
  await expect(proposed).toHaveAttribute("data-proposed", "true");
  const snapped = Number(
    (await value(page, "scene-proposed-pose", "x").textContent())?.replace(
      "−",
      "-",
    ),
  );
  expect(Math.abs(snapped % 10)).toBeLessThan(1e-6);
  await page.keyboard.press("Escape");
  await expect(proposed).toHaveAttribute("data-proposed", "false");
});

test("plays on from a moment past at the clock's speed, and goes back to live", async ({
  page,
}) => {
  // Long enough to go back into.
  await page.waitForTimeout(3000);
  const back = BigInt(Date.now() - 2000) * 1_000_000n;
  await sceneAt(page, back);
  const moment = page.getByTestId("scene-moment");
  const from = BigInt((await moment.getAttribute("data-t-ns")) ?? "0");
  const play = page.getByTestId("scene-time-play");
  await play.click();
  await expect(play).toHaveAttribute("aria-pressed", "true");
  await expect
    .poll(async () => BigInt((await moment.getAttribute("data-t-ns")) ?? "0"))
    .toBeGreaterThan(from);
  // A second of playing moves the moment on about a second, still behind live data.
  // Timed in the page, by its own clock: Playwright's round trips to a busy computer
  // take long enough to make the moment look faster than the clock. The camera's clouds
  // are counted as they arrive: asked for back to back, some fifty a second of several
  // megabytes each, they came faster than Playwright, which copies every WebSocket
  // message a WebKit page receives, could pass them on, and the page stopped answering
  // it (see `learnings.md`, 2026-11-30).
  const { playedMs, elapsedMs, clouds } = await moment.evaluate(
    (shown: HTMLElement) =>
      new Promise<{ playedMs: number; elapsedMs: number; clouds: number }>(
        (resolve) => {
          const at = () => BigInt(shown.dataset.tNs ?? "0");
          let clouds = 0;
          const arrivals = new MutationObserver((changes) => {
            for (const change of changes)
              if ((change.target as HTMLElement).dataset.camera) clouds++;
          });
          arrivals.observe(document.body, {
            subtree: true,
            attributes: true,
            attributeFilter: ["data-t-ns"],
          });
          const first = at();
          const started = performance.now();
          setTimeout(() => {
            arrivals.disconnect();
            resolve({
              playedMs: Number(at() - first) / 1e6,
              elapsedMs: performance.now() - started,
              clouds,
            });
          }, 1000);
        },
      ),
  );
  expect(playedMs).toBeGreaterThan(elapsedMs * 0.5);
  expect(playedMs).toBeLessThanOrEqual(elapsedMs + 100);
  // Clouds of the moments played, but no more than ten a second, as live.
  expect(clouds).toBeGreaterThan(0);
  expect(clouds).toBeLessThanOrEqual(Math.ceil(elapsedMs / 100) + 1);
  await expect(moment).toHaveAttribute("data-live", "false");
  await page.screenshot({ path: "test-results/scene-page-playing.png" });

  // Paused, it stays; Live goes back to following the machine.
  await play.click();
  await expect(play).toHaveAttribute("aria-pressed", "false");
  await page.getByTestId("scene-time-live").click();
  await expect(moment).toHaveAttribute("data-live", "true");
  await page.screenshot({ path: "test-results/scene-page.png" });
});
