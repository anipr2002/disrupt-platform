import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { treeRow } from "./helpers";

/**
 * Calibrating a camera in the Scene, against a viam-server of its own on 18117, run by
 * these tests' engine from a configuration file, with Disrupt's board camera
 * (`modules/robot/boardcamera`). The camera truly hangs 600 mm above the world
 * looking straight down, through a lens these tests know; its configuration says it
 * is somewhere else and has a lens it does not. It waves a 9 × 6 board in front of
 * itself, a new pose every 700 ms by the clock, until told to put it down at rest at a
 * known place in the world.
 */

const ENGINE = { url: "ws://127.0.0.1:4802", token: "calibration" };
const PAGE = "/?port=4802&token=calibration&viam=1";
const ROOT = path.resolve(__dirname, "../../..");
const MODULE = path.join(ROOT, "target/robot-module/disrupt-robot-calibration");
const CAMERA = "board_cam";
const PERIOD_MS = 700;

/** The lens the camera truly has. */
const LENS = {
  fx: 604,
  fy: 601.5,
  ppx: 324.2,
  ppy: 236.9,
  rk1: -0.18,
  rk2: 0.05,
  rk3: 0,
  tp1: 0.0009,
  tp2: -0.0006,
};
/** Where it truly is: 600 mm up, looking down, its x along the world's −x. */
const ABOVE = 600;
/** Where the board rests: face up, its middle under the camera. */
const REST = { x: -100, y: -62.5, z: 0 };

/** Board poses in the camera's frame, tilted every way, facing it. */
const WAVING = [
  [0, 0, 180, 0, 0, 620],
  [0.35, 0, 175, -40, 20, 600],
  [-0.35, 0.05, 185, 40, -20, 610],
  [0, 0.4, 170, 30, 30, 590],
  [0.05, -0.4, 190, -30, -30, 600],
  [0.3, 0.3, 200, 0, 0, 640],
  [-0.3, -0.3, 160, 0, 0, 630],
  [0.2, -0.25, 215, -20, 10, 580],
  [-0.25, 0.2, 145, 20, -10, 590],
  [0.45, 0.1, 180, -50, 0, 640],
  [-0.1, -0.45, 180, 50, 0, 640],
].map(([oX, oY, theta, dx, dy, z]) => ({
  translation: { x: -100 + dx, y: 62.5 + dy, z },
  orientation: { o_x: oX, o_y: oY, o_z: -1, theta },
}));

test.describe.configure({ mode: "serial" });

let configFile = "";

function writeMachine() {
  configFile = path.join(
    mkdtempSync(path.join(tmpdir(), "disrupt-e2e-calibration-")),
    "machine.json",
  );
  writeFileSync(
    configFile,
    `${JSON.stringify(
      {
        network: { bind_address: "localhost:18117" },
        modules: [{ type: "local", name: "disrupt", executable_path: MODULE }],
        components: [
          {
            name: CAMERA,
            api: "rdk:component:camera",
            model: "disrupt:sim:boardcamera",
            attributes: {
              width_px: 640,
              height_px: 480,
              lens: LENS,
              place: {
                translation: { x: 0, y: 0, z: ABOVE },
                orientation: { o_x: 0, o_y: 0, o_z: -1, theta: 0 },
              },
              board: { columns: 9, rows: 6, square_mm: 25 },
              waving: WAVING,
              period_ms: PERIOD_MS,
              rest: { translation: REST },
              // A guess, as a camera never calibrated has.
              intrinsic_parameters: {
                width_px: 640,
                height_px: 480,
                fx: 520,
                fy: 520,
                ppx: 320,
                ppy: 240,
              },
            },
            // Measured by eye: 40 mm out, too high and a little turned.
            frame: {
              parent: "world",
              translation: { x: 40, y: -25, z: 640 },
              orientation: {
                type: "ov_degrees",
                value: { x: 0.05, y: 0, z: -1, th: 3 },
              },
            },
          },
          {
            // For move mode, which the calibration panel takes turns with.
            name: "arm1",
            api: "rdk:component:arm",
            model: "rdk:builtin:fake",
            attributes: { "arm-model": "ur5e" },
            frame: { parent: "world", translation: { x: 500, y: 300, z: 0 } },
          },
          {
            name: "table",
            api: "rdk:component:generic",
            model: "rdk:builtin:fake",
            frame: {
              parent: "world",
              translation: { x: 0, y: 0, z: -10 },
              geometry: { type: "box", x: 600, y: 400, z: 20 },
            },
          },
        ],
      },
      null,
      2,
    )}\n`,
  );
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
  writeMachine();
  await engine(async (link) => {
    await link.runMachine(configFile);
    await expect
      .poll(async () => (await link.machine()).state, { timeout: 120_000 })
      .toBe("connected");
  });
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine()).catch(() => undefined);
});

/** Opens the Scene on the machine, once its frames are drawn. */
async function openScene(page: Page) {
  await page.goto(`${PAGE}#/`);
  await page.evaluate(() => localStorage.clear());
  await page.goto(`${PAGE}#/scene`);
  // three.js is fetched the first time the page is shown.
  await expect(page.getByTestId("scene")).toBeVisible({ timeout: 30_000 });
  await expect(frameRow(page, CAMERA)).toBeVisible({ timeout: 30_000 });
  // The arm's links fill the tree; folded, the camera views are in sight below.
  const fold = page.getByRole("button", { name: "Fold arm1", exact: true });
  await expect(fold).toBeAttached({ timeout: 30_000 });
  await fold.click({ force: true });
  await expect(frameRow(page, "arm1")).toHaveAttribute(
    "aria-expanded",
    "false",
  );
}

const frameRow = (page: Page, name: string) =>
  page.getByTestId("scene-frames").locator(`[data-id="f:${name}"]`);
const viewRow = (page: Page) =>
  page
    .getByTestId("scene-frames")
    .locator(`[data-id="e:camera-views/${CAMERA}"]`);
const panel = (page: Page) => page.getByTestId("calibration");
const found = (page: Page) => page.getByTestId("calibration-found");
const number = async (page: Page, id: string) =>
  Number(await page.getByTestId(id).getAttribute("data-value"));

/** How many pixels of the scene's canvas are drawn darker than its quiet grid. */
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

/** Which of the camera's waving poses a picture taken at `tNs` shows. */
const poseAt = (tNs: bigint) =>
  Number((tNs / 1_000_000n / BigInt(PERIOD_MS)) % BigInt(WAVING.length));

/**
 * Waits for a picture showing the whole board, taken after `after`, and gives its
 * time. The board is found in the picture shown, and that picture is what is taken.
 */
async function nextBoard(page: Page, after: bigint): Promise<bigint> {
  let at = 0n;
  await expect
    .poll(
      async () => {
        const words = found(page);
        at = BigInt((await words.getAttribute("data-t-ns")) ?? "0");
        return at > after && (await words.getAttribute("data-found")) === "54";
      },
      { timeout: 20_000, intervals: [50] },
    )
    .toBe(true);
  return at;
}

test("draws what each camera sees from its frame and lens", async ({
  page,
}) => {
  await openScene(page);
  await expect(treeRow(page, "Camera views")).toBeVisible({ timeout: 15_000 });
  await expect(viewRow(page)).toContainText("view");
  // The camera's view hangs from its frame.
  await viewRow(page).click();
  await expect(page.getByTestId("scene-selected-parent")).toContainText(CAMERA);
  await page.getByTestId("scene-view").focus();
  await page.keyboard.press("-");

  // Hiding the views takes their lines out of the picture.
  await page.getByTestId("scene-view").click({ position: { x: 5, y: 5 } });
  const shown = await inkedPixels(page);
  await treeRow(page, "Camera views").hover();
  await page
    .getByRole("button", { name: "Hide Camera views", exact: true })
    .click();
  await expect
    .poll(() => inkedPixels(page), { timeout: 10_000 })
    .toBeLessThan(shown - 200);
  await page
    .getByRole("button", { name: "Show Camera views", exact: true })
    .click();
  await page.screenshot({ path: "test-results/calibration-frustum.png" });
});

test("calibrates the lens from pictures of the board, places the camera, and saves both", async ({
  page,
}) => {
  test.setTimeout(240_000);
  await engine((link) => link.doCommand(CAMERA, { pick_up: true }));
  await openScene(page);
  await frameRow(page, CAMERA).click();
  await page.getByTestId("scene-calibrate").click();
  await expect(panel(page)).toBeVisible();
  await expect(found(page)).toHaveAttribute("data-found", "54", {
    timeout: 30_000,
  });
  // Until the person says where the board is, nothing is predicted.
  await expect(page.getByTestId("calibration-off")).toBeHidden();

  // A picture of each pose the board is waved through, as a person takes them: the
  // press keeps the newest look, which may already be the next pose.
  const count = page.getByTestId("calibration-count");
  const poses = new Set<number>();
  let pictures = 0;
  let after = 0n;
  const until = Date.now() + 120_000;
  while (poses.size < WAVING.length && Date.now() < until) {
    after = await nextBoard(page, after);
    if (poses.has(poseAt(after))) continue;
    const taken = Number(await count.getAttribute("data-count"));
    await page.getByTestId("calibration-take").click({ force: true });
    await expect
      .poll(async () => Number(await count.getAttribute("data-count")), {
        timeout: 2_000,
      })
      .toBeGreaterThan(taken)
      .catch(() => undefined);
    const last = await count.getAttribute("data-last-t-ns");
    if (Number(await count.getAttribute("data-count")) > taken && last) {
      // Usually the pose looked at; now and then the next, which may be one taken.
      poses.add(poseAt(BigInt(last)));
      pictures += 1;
    }
  }
  expect(poses.size, "poses taken").toBeGreaterThanOrEqual(8);
  await expect(count).toContainText(`${pictures} pictures`);

  // The lens found is the camera's true one, and the corners fit it.
  await expect(page.getByTestId("calibration-lens")).toBeVisible({
    timeout: 15_000,
  });
  for (const [name, truth] of [
    ["fx", LENS.fx],
    ["fy", LENS.fy],
    ["ppx", LENS.ppx],
    ["ppy", LENS.ppy],
  ] as const) {
    const got = await number(page, `calibration-${name}`);
    expect(Math.abs(got - truth), `${name} ${got}`).toBeLessThan(2.5);
  }
  const rk1 = await number(page, "calibration-rk1");
  expect(Math.abs(rk1 - LENS.rk1), `rk1 ${rk1}`).toBeLessThan(0.02);
  const error = await number(page, "calibration-error");
  expect(error).toBeLessThan(0.3);
  await expect(page.getByTestId("calibration-error")).toHaveText(
    `${error.toFixed(2)} px`,
  );
  await page.screenshot({ path: "test-results/calibration-lens.png" });

  // Put down where it is known to be, the board shows where the camera is.
  const putAt = BigInt(Date.now()) * 1_000_000n;
  await engine((link) => link.doCommand(CAMERA, { put_down: true }));
  for (const [name, value] of Object.entries(REST)) {
    await page.getByLabel(`Board ${name}`, { exact: true }).fill(String(value));
  }
  // As configured, the camera puts the board well away from where it is seen.
  await nextBoard(page, putAt + 500_000_000n);
  await expect(page.getByTestId("calibration-off")).toBeVisible();
  const before = Number(
    await page.getByTestId("calibration-off").getAttribute("data-apart-px"),
  );
  expect(before).toBeGreaterThan(20);
  await page.getByTestId("calibration-take-place").click();
  await expect(page.getByTestId("calibration-placed")).toBeVisible({
    timeout: 15_000,
  });
  const at = {
    x: await number(page, "calibration-placed-x"),
    y: await number(page, "calibration-placed-y"),
    z: await number(page, "calibration-placed-z"),
    o_z: await number(page, "calibration-placed-o_z"),
  };
  expect(Math.hypot(at.x, at.y, at.z - ABOVE), JSON.stringify(at)).toBeLessThan(
    3,
  );
  expect(at.o_z).toBeLessThan(-0.9999);
  // Placed as found, the camera puts the board where it is seen.
  await expect
    .poll(
      async () =>
        Number(
          await page
            .getByTestId("calibration-off")
            .getAttribute("data-apart-px"),
        ),
      { timeout: 10_000 },
    )
    .toBeLessThan(1);
  await page.screenshot({ path: "test-results/calibration-placed.png" });

  // What saving changes is shown first, then saved as a version of the file.
  const versionsBefore = await engine(
    async (link) => (await link.configVersions()).versions.length,
  );
  await page.getByTestId("calibration-review").click();
  await expect(page.getByTestId("calibration-diff")).toContainText(
    "intrinsic_parameters",
    { timeout: 30_000 },
  );
  await page.screenshot({ path: "test-results/calibration-diff.png" });

  // Someone changes the file meanwhile: nothing is saved over it, and the panel says so.
  const meanwhile = JSON.parse(readFileSync(configFile, "utf8"));
  meanwhile.components.find(
    (c: { name: string }) => c.name === "table",
  ).frame.translation.x = 15;
  writeFileSync(configFile, `${JSON.stringify(meanwhile, null, 2)}\n`);
  await page.getByTestId("calibration-save").click();
  await expect(page.getByTestId("calibration-failed")).toHaveAttribute(
    "data-elsewhere",
    "true",
  );
  await expect(page.getByTestId("calibration-failed")).toContainText(
    "changed elsewhere",
  );
  await expect(page.getByTestId("calibration-rebase")).toBeInViewport();
  await page.screenshot({ path: "test-results/calibration-elsewhere.png" });
  // Put on the new file, it is shown again and saved, keeping the other change.
  await page.getByTestId("calibration-rebase").click();
  await expect(page.getByTestId("calibration-diff")).toContainText(
    "intrinsic_parameters",
    { timeout: 30_000 },
  );
  await page.getByTestId("calibration-save").click();
  await expect(page.getByTestId("calibration-saved")).toBeVisible();

  const saved = JSON.parse(readFileSync(configFile, "utf8"));
  const cam = saved.components.find((c: { name: string }) => c.name === CAMERA);
  expect(
    Math.abs(cam.attributes.intrinsic_parameters.fx - LENS.fx),
  ).toBeLessThan(2.5);
  expect(cam.attributes.distortion_parameters.rk1).toBeCloseTo(LENS.rk1, 1);
  expect(cam.attributes.lens).toEqual(LENS);
  expect(cam.frame.parent).toBe("world");
  expect(Math.abs(cam.frame.translation.z - ABOVE)).toBeLessThan(3);
  expect(cam.frame.orientation.type).toBe("ov_degrees");
  expect(
    saved.components.find((c: { name: string }) => c.name === "table").frame
      .translation.x,
  ).toBe(15);
  await expect
    .poll(
      () =>
        engine(async (link) => (await link.configVersions()).versions.length),
      { timeout: 15_000 },
    )
    .toBeGreaterThan(versionsBefore);

  // viam-server takes the new frame and lens; the camera's view moves with them.
  await expect
    .poll(
      // While viam-server rebuilds the camera, it says it is not ready.
      () =>
        engine(
          async (link) => (await link.cameraLens(CAMERA)).intrinsics?.fx,
        ).catch(() => null),
      { timeout: 30_000 },
    )
    .toBeCloseTo(cam.attributes.intrinsic_parameters.fx, 2);
  await page
    .getByTestId("calibration")
    .getByRole("button", { name: "Close" })
    .click();
  await frameRow(page, CAMERA).click();
  await expect
    .poll(
      async () =>
        Number(
          await page
            .getByTestId("scene-pose")
            .locator('[data-value="z"]')
            .textContent(),
        ),
      { timeout: 30_000 },
    )
    .toBeCloseTo(cam.frame.translation.z, 1);
  await page.screenshot({ path: "test-results/calibration-saved.png" });
});

test("takes turns with build mode and move mode, keeping its pictures", async ({
  page,
}) => {
  await openScene(page);
  const pressed = (name: string) =>
    expect(page.getByTestId(name)).toHaveAttribute("aria-pressed", "true");
  const notPressed = (name: string) =>
    expect(page.getByTestId(name)).toHaveAttribute("aria-pressed", "false");

  // Calibrate leaves build mode.
  await frameRow(page, CAMERA).click();
  await page.getByTestId("scene-frames").focus();
  await page.keyboard.press("b");
  await pressed("scene-build");
  await page.getByTestId("scene-calibrate").click();
  await expect(panel(page)).toBeVisible();
  await notPressed("scene-build");
  await expect(found(page)).toHaveAttribute("data-found", "54", {
    timeout: 30_000,
  });
  // Take works only while the board is seen in the newest look; under load a look
  // can fail and leave it unseen for a moment, when the press does nothing.
  const count = page.getByTestId("calibration-count");
  await expect(async () => {
    if ((await count.getAttribute("data-count")) === "0")
      await page.getByTestId("calibration-take").click({ force: true });
    await expect(count).toHaveAttribute("data-count", "1", { timeout: 2_000 });
  }).toPass({ timeout: 30_000 });

  // Move mode puts the panel away, and Calibrate brings it back as it was.
  await page.getByTestId("scene-view").focus();
  await page.keyboard.press("e");
  await pressed("scene-move-arm");
  await expect(panel(page)).toBeHidden();
  await page.keyboard.press("e");
  await notPressed("scene-move-arm");
  await frameRow(page, CAMERA).click();
  await page.getByTestId("scene-calibrate").click();
  await expect(panel(page)).toBeVisible();
  await expect(page.getByTestId("calibration-count")).toHaveAttribute(
    "data-count",
    "1",
  );
  // Once the panel has slid fully open.
  await expect
    .poll(async () => (await panel(page).boundingBox())?.x ?? 0)
    .toBeGreaterThan(0);
  await expect
    .poll(async () => {
      const box = await page
        .locator('[data-panel="calibration"]')
        .boundingBox();
      return box?.width ?? 0;
    })
    .toBeGreaterThan(400);
  await page.screenshot({ path: "test-results/calibration-modes.png" });

  // Build mode puts it away too; with a change not saved, Calibrate waits.
  await treeRow(page, "table").click();
  await page.getByTestId("scene-frames").focus();
  await page.keyboard.press("b");
  await pressed("scene-build");
  await expect(panel(page)).toBeHidden();
  const z = page
    .getByTestId("build-editor")
    .getByLabel("Position z", { exact: true });
  await z.fill("-40");
  await z.press("Enter");
  await expect(page.getByTestId("build-unsaved")).toBeVisible();
  await frameRow(page, CAMERA).click();
  await expect(page.getByTestId("scene-calibrate")).toBeDisabled();
  await expect(page.getByTestId("scene-calibrate")).toHaveAttribute(
    "title",
    "Save or discard build mode's changes first",
  );
  await page.screenshot({ path: "test-results/calibration-build-waits.png" });
  await page.getByRole("button", { name: "Discard", exact: true }).click();
  await expect(page.getByTestId("scene-calibrate")).toBeEnabled();
});
