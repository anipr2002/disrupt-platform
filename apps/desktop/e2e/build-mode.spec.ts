import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { BUILD_FOLDER } from "./build-folder";
import { treeRow } from "./helpers";

/**
 * The Scene's build mode: frames moved and shaped, obstacles added and taken out, and
 * saved to the configuration of a machine this app runs from a file, through an
 * engine these tests have to themselves (`?port=4801&token=build`), which keeps the
 * file's versions and records into folders made fresh for each run. The machine is a
 * fake UR5e at the world's origin, a table to one side and a ball on it, served on
 * 18116.
 */

const ENGINE = { url: "ws://127.0.0.1:4801", token: "build" };
const PAGE = "/?port=4801&token=build&viam=1";
const MACHINE = "localhost:18116";
const FILE = path.join(BUILD_FOLDER, "machine.json");

/** Where the arms start: bent, away from the arm's singularities. */
const BENT = [0, -68.75, 80.21, -103.13, -89.95, 0];

test.describe.configure({ mode: "serial" });

const BASELINE = `${JSON.stringify(
  {
    network: { bind_address: MACHINE },
    components: [
      {
        name: "arm1",
        api: "rdk:component:arm",
        model: "rdk:builtin:fake",
        attributes: { "arm-model": "ur5e" },
        frame: { parent: "world" },
      },
      {
        name: "table",
        api: "rdk:component:generic",
        model: "rdk:builtin:fake",
        frame: {
          parent: "world",
          translation: { x: 0, y: 900, z: -20 },
          orientation: {
            type: "euler_angles",
            value: { roll: 0, pitch: 0, yaw: 0.3 },
          },
          geometry: { type: "box", x: 600, y: 400, z: 40, label: "top" },
        },
      },
      {
        name: "ball",
        api: "rdk:component:sensor",
        model: "rdk:builtin:fake",
        frame: {
          parent: "table",
          translation: { x: 100, y: 100, z: 70 },
          geometry: { type: "sphere", r: 50 },
        },
      },
    ],
  },
  null,
  2,
)}\n`;

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

/** The machine's frame system as the engine has it now. */
const frames = () => engine(async (link) => (await link.frameSystem()).system);

/** Where `name`'s frame sits in its parent, as viam-server says. */
async function offsetOf(name: string) {
  const system = await frames();
  return system?.frames.find((f) => f.name === name) ?? null;
}

const file = () => JSON.parse(readFileSync(FILE, "utf8"));
const component = (name: string) =>
  (file().components as Array<{ name: string; frame?: unknown }>).find(
    (c) => c.name === name,
  );

test.beforeEach(async ({ page }) => {
  test.setTimeout(120_000);
  // Each test starts from the same file, run afresh.
  writeFileSync(FILE, BASELINE);
  await engine(async (link) => {
    await link.runMachine(FILE);
    await expect
      .poll(async () => (await link.machine()).state, { timeout: 30_000 })
      .toBe("connected");
  });
  await expect
    .poll(async () => (await offsetOf("ball"))?.offset.x, { timeout: 30_000 })
    .toBe(100);
  await page.goto(`${PAGE}#/`);
  await page.evaluate(() => localStorage.clear());
  await page.goto(`${PAGE}#/scene`);
  await expect(page.getByTestId("scene")).toBeVisible({ timeout: 30_000 });
  await expect(treeRow(page, "ball")).toBeVisible({ timeout: 30_000 });
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine());
});

const editor = (page: Page) => page.getByTestId("build-editor");
const field = (page: Page, name: string) =>
  editor(page).getByLabel(name, { exact: true });
const unsaved = (page: Page) => page.getByTestId("build-unsaved");
const said = (page: Page) => page.getByTestId("build-said");

/** Types `value` into the editor's field `name` and takes it with Enter. */
async function type(page: Page, name: string, value: number) {
  await field(page, name).fill(String(value));
  await field(page, name).press("Enter");
}

/** Selects `name` in the World tree and turns build mode on, with the keyboard. */
async function buildOn(page: Page, name?: string) {
  if (name) await treeRow(page, name).click();
  await page.getByTestId("scene-frames").focus();
  await page.keyboard.press("b");
  await expect(page.getByTestId("scene-build")).toHaveAttribute(
    "aria-pressed",
    "true",
  );
}

/** Drags the gizmo's x arrow outwards by `pixels` along it on screen. */
async function dragX(page: Page, pixels: number) {
  const view = page.getByTestId("scene-view");
  await expect(view).toHaveAttribute("data-gizmo", /handles/);
  const { at, handles } = JSON.parse(
    (await view.getAttribute("data-gizmo")) ?? "{}",
  ) as { at: [number, number]; handles: Array<[number, number] | null> };
  const end = handles[0];
  if (!end) throw new Error("the x arrow is off screen");
  const grab = [at[0] + (end[0] - at[0]) * 0.6, at[1] + (end[1] - at[1]) * 0.6];
  const box = await view.boundingBox();
  if (!box) throw new Error("no view");
  const length = Math.hypot(end[0] - at[0], end[1] - at[1]);
  const [dx, dy] = [(end[0] - at[0]) / length, (end[1] - at[1]) / length];
  await page.mouse.move(box.x + grab[0], box.y + grab[1]);
  await page.mouse.down();
  for (let step = 1; step <= 8; step++) {
    await page.mouse.move(
      box.x + grab[0] + (dx * pixels * step) / 8,
      box.y + grab[1] + (dy * pixels * step) / 8,
    );
  }
  await page.mouse.up();
}

const number = (text: string | null) => Number((text ?? "").replace("−", "-"));

test("moves a frame with the pointer, and saves it to the file the machine runs", async ({
  page,
}) => {
  await buildOn(page, "ball");
  await page.keyboard.press("f");
  const worldX = number(
    await page
      .getByTestId("scene-pose")
      .locator('[data-value="x"]')
      .textContent(),
  );

  await dragX(page, 80);

  // The ball is drawn where it would go, and marked as not saved everywhere.
  await expect(unsaved(page)).toHaveText("1 change not saved");
  await expect(editor(page)).toHaveAttribute("data-changed", "true");
  await expect(treeRow(page, "ball").getByTestId("tree-unsaved")).toBeVisible();
  await expect(
    page.locator('[data-label="f:ball"][data-unsaved="true"]'),
  ).toBeVisible();
  const movedX = number(
    await page
      .getByTestId("scene-pose")
      .locator('[data-value="x"]')
      .textContent(),
  );
  expect(movedX).toBeGreaterThan(worldX + 5);
  // The drag went along the world's x, which the table's turn makes both its x and y.
  const x = Number(await field(page, "Position x").inputValue());
  const y = Number(await field(page, "Position y").inputValue());
  expect(x).toBeGreaterThan(100);
  expect(y).toBeLessThan(100);
  await expect(field(page, "Position z")).toHaveValue("70");
  expect(component("ball")).toMatchObject({
    frame: { translation: { x: 100, y: 100, z: 70 } },
  });

  // What saving changes, as a diff.
  await page.getByRole("button", { name: "Review" }).click();
  await expect(
    page
      .getByTestId("build-review")
      .locator('[data-line-type="change-addition"]')
      .filter({ hasText: String(x) })
      .first(),
  ).toBeVisible({ timeout: 15_000 });
  await page.screenshot({ path: "test-results/build-mode-moved.png" });

  await page.keyboard.press("Meta+s");

  await expect(said(page)).toContainText("Saved");
  await expect(unsaved(page)).toHaveText("Nothing to save");
  expect(component("ball")).toEqual({
    name: "ball",
    api: "rdk:component:sensor",
    model: "rdk:builtin:fake",
    frame: {
      parent: "table",
      translation: { x, y, z: 70 },
      geometry: { type: "sphere", r: 50 },
    },
  });
  // Everything else in the file is as it was.
  expect(component("table")).toEqual(
    (JSON.parse(BASELINE).components as Array<{ name: string }>).find(
      (c) => c.name === "table",
    ),
  );
  // viam-server applies it, and the scene shows its frame system, with no mark left.
  await expect
    .poll(async () => (await offsetOf("ball"))?.offset.x, { timeout: 20_000 })
    .toBeCloseTo(x, 6);
  expect(
    Math.abs(
      number(
        await page
          .getByTestId("scene-pose")
          .locator('[data-value="x"]')
          .textContent(),
      ) - movedX,
    ),
  ).toBeLessThan(0.02);
  await expect(treeRow(page, "ball").getByTestId("tree-unsaved")).toHaveCount(
    0,
  );
  await expect(page.locator('[data-label][data-unsaved="true"]')).toHaveCount(
    0,
  );
  await page.screenshot({ path: "test-results/build-mode-saved.png" });
});

/** The newest value of each of the arm's signals named. */
async function readArm(names: string[]): Promise<number[]> {
  return engine(async (link) => {
    const catalog = await link.catalog();
    const ids = names.map(
      (name) =>
        catalog.signals.find(
          (s) => s.source === MACHINE && s.name === `arm1/${name}`,
        )?.id,
    );
    const latest = catalog.latestNs;
    if (ids.some((id) => id === undefined) || latest === null) return [];
    const readings = await link.read({
      signals: ids as number[],
      t0Ns: latest,
      t1Ns: latest,
    });
    return ids.map(
      (id) =>
        readings.find((r) => r.signalId === id)?.atEnd?.value ?? Number.NaN,
    );
  });
}

const JOINTS = [0, 1, 2, 3, 4, 5].map((i) => `joint${i}`);
const END = ["x", "y", "z", "o_x", "o_y", "o_z", "theta"].map(
  (n) => `end/${n}`,
);
const close = (a: number[], b: number[], within = 1e-6) =>
  a.length === b.length &&
  a.every((v, i) => Math.abs(v - (b[i] ?? 0)) <= within);

test("adds an obstacle, saves it, and a planned move goes around it", async ({
  page,
}) => {
  await engine((link) =>
    link.control("arm1", { do: "arm_joints", positions: BENT }),
  );
  await expect
    .poll(async () => close(await readArm(JOINTS), BENT), { timeout: 15_000 })
    .toBe(true);
  await page.waitForTimeout(200);
  const [x, y, z, o_x, o_y, o_z, theta] = await readArm(END);
  const goal = { x, y, z: z - 300, o_x, o_y, o_z, theta };
  // With nothing in the way, the end goes straight there.
  const straight = await engine((link) =>
    link.plan("arm1", { frame: "world", pose: goal }),
  );
  expect(straight.steps).toHaveLength(2);

  // A slab 100 mm below the end, across its straight way down, in the world.
  await buildOn(page);
  await page.keyboard.press("o");
  await expect(treeRow(page, "obstacle-1")).toBeVisible();
  await expect(page.getByTestId("scene-selected-name")).toHaveText(
    "obstacle-1",
  );
  await type(page, "Position x", Number(x.toFixed(2)));
  await type(page, "Position y", Number((y - 20).toFixed(2)));
  await type(page, "Position z", Number((z - 100).toFixed(2)));
  await type(page, "Size x", 300);
  await type(page, "Size y", 160);
  await type(page, "Size z", 40);
  await expect(unsaved(page)).toHaveText("1 change not saved");
  await page.screenshot({ path: "test-results/build-mode-obstacle.png" });

  await page.getByRole("button", { name: "Save", exact: true }).click();

  await expect(said(page)).toContainText("Saved");
  expect(component("obstacle-1")).toEqual({
    name: "obstacle-1",
    api: "rdk:component:generic",
    model: "rdk:builtin:obstacle",
    attributes: { geometries: [{ type: "box", x: 300, y: 160, z: 40 }] },
    frame: {
      parent: "world",
      translation: {
        x: Number(x.toFixed(2)),
        y: Number((y - 20).toFixed(2)),
        z: Number((z - 100).toFixed(2)),
      },
    },
  });
  await expect
    .poll(async () => (await offsetOf("obstacle-1"))?.model?.links.length, {
      timeout: 20_000,
    })
    .toBe(1);

  // Out of build mode, the Scene's own planner goes around it.
  await page.getByTestId("scene-build").click();
  await page.getByTestId("plan-a-move").click();
  const form = page.getByTestId("plan-form");
  await form.getByLabel("z", { exact: true }).fill(String(z - 300));
  await form.getByRole("button", { name: "Plan", exact: true }).click();
  const panel = page.getByTestId("plan-panel");
  await expect(panel).toBeVisible({ timeout: 30_000 });
  const planNumber = Number(await panel.getAttribute("data-plan"));
  const plan = await engine((link) => link.planned(planNumber));
  expect(plan.steps.length).toBeGreaterThan(2);
  expect(plan.pathMm).toBeGreaterThan(straight.pathMm);
  expect(plan.touching).toEqual([]);
  await page.screenshot({ path: "test-results/build-mode-planned-around.png" });
});

test("discards what is not saved", async ({ page }) => {
  await buildOn(page, "ball");
  await type(page, "Position x", 160);
  await expect(unsaved(page)).toHaveText("1 change not saved");
  await page.keyboard.press("Escape");

  await page.getByRole("button", { name: "Discard" }).click();

  await expect(unsaved(page)).toHaveText("Nothing to save");
  await treeRow(page, "ball").click();
  await expect(field(page, "Position x")).toHaveValue("100");
  await expect(treeRow(page, "ball").getByTestId("tree-unsaved")).toHaveCount(
    0,
  );
  expect(readFileSync(FILE, "utf8")).toBe(BASELINE);
});

test("puts back an earlier version from Configure, and the Scene follows", async ({
  page,
}) => {
  await buildOn(page, "ball");
  await type(page, "Position x", 180);
  await page.keyboard.press("Meta+s");
  await expect(said(page)).toContainText("Saved");
  await expect
    .poll(async () => (await offsetOf("ball"))?.offset.x, { timeout: 20_000 })
    .toBe(180);

  await page.goto(`${PAGE}#/configure`);
  const panel = page.getByRole("complementary", { name: "Configuration" });
  await panel.getByText("History", { exact: true }).click();
  const versions = panel.getByRole("list", { name: "Versions" });
  await expect(versions.getByRole("button").first()).toHaveText(/Saved here$/);
  await versions.getByRole("button").nth(1).click();
  await panel.getByRole("button", { name: "Put back in the editor" }).click();
  await panel.getByRole("button", { name: "Save", exact: true }).click();

  await expect
    .poll(async () => (await offsetOf("ball"))?.offset.x, { timeout: 20_000 })
    .toBe(100);
  expect(component("ball")).toMatchObject({
    frame: { translation: { x: 100 } },
  });
  await page.goto(`${PAGE}#/scene`);
  await buildOn(page, "ball");
  await expect(field(page, "Position x")).toHaveValue("100");
  await expect(unsaved(page)).toHaveText("Nothing to save");
});

test("says when the file changed elsewhere, rather than writing over it", async ({
  page,
}) => {
  await buildOn(page, "ball");
  await type(page, "Position x", 130);
  const elsewhere = BASELINE.replace('"y": 900', '"y": 950');
  writeFileSync(FILE, elsewhere);

  await page.keyboard.press("Meta+s");

  await expect(said(page)).toContainText("changed elsewhere");
  expect(readFileSync(FILE, "utf8")).toBe(elsewhere);
  await page.screenshot({
    path: "test-results/build-mode-changed-elsewhere.png",
  });

  await page
    .getByRole("button", { name: "Put my changes on the new file" })
    .click();
  await page.getByRole("button", { name: "Save", exact: true }).click();

  await expect(said(page)).toContainText("Saved");
  expect(component("table")).toMatchObject({
    frame: { translation: { y: 950 } },
  });
  expect(component("ball")).toMatchObject({
    frame: { translation: { x: 130 } },
  });
});

test("takes out an obstacle only once Delete is confirmed", async ({
  page,
}) => {
  await buildOn(page);
  await page.keyboard.press("o");
  await page.keyboard.press("Meta+s");
  await expect(said(page)).toContainText("Saved");
  expect(component("obstacle-1")).toBeDefined();
  await expect
    .poll(async () => (await offsetOf("obstacle-1")) !== null, {
      timeout: 20_000,
    })
    .toBe(true);
  await page.getByTestId("scene-view").focus();

  await page.keyboard.press("Delete");
  await expect(page.getByTestId("build-remove-confirm")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("build-remove-confirm")).toHaveCount(0);
  await expect(unsaved(page)).toHaveText("Nothing to save");

  await page.getByTestId("scene-view").focus();
  await page.keyboard.press("Delete");
  await page.keyboard.press("Enter");

  await expect(unsaved(page)).toHaveText("1 change not saved");
  await expect(treeRow(page, "obstacle-1")).toHaveCount(0);
  await page.keyboard.press("Meta+s");
  await expect(said(page)).toContainText("Saved");
  expect(component("obstacle-1")).toBeUndefined();
});

test("keys typed while build mode reads the configuration wait for it", async ({
  page,
}) => {
  // The engine's answer to `config` held back a second, as a busy engine's can be;
  // every other message passes as it is.
  await page.routeWebSocket(/:4801/, (socket) => {
    const server = socket.connectToServer();
    const reads = new Set<number>();
    const asked = (message: string) => {
      try {
        return JSON.parse(message) as { type?: string; id?: number };
      } catch {
        return {};
      }
    };
    socket.onMessage((message) => {
      if (typeof message === "string") {
        const request = asked(message);
        if (request.type === "config" && request.id !== undefined)
          reads.add(request.id);
      }
      server.send(message);
    });
    server.onMessage((message) => {
      const id = typeof message === "string" ? asked(message).id : undefined;
      if (id !== undefined && reads.has(id))
        setTimeout(() => socket.send(message), 1000);
      else socket.send(message);
    });
  });
  await page.reload();
  await expect(treeRow(page, "ball")).toBeVisible({ timeout: 30_000 });
  const building = page.getByTestId("scene-build");
  await page.getByTestId("scene-frames").focus();

  // An obstacle asked for before build mode is on.
  await page.keyboard.press("b");
  await page.keyboard.press("o");

  await expect(building).toHaveAttribute("aria-pressed", "true");
  await expect(unsaved(page)).toHaveText("1 change not saved");

  // Off and on again at once: on, then off.
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Discard" }).click();
  await expect(unsaved(page)).toHaveText("Nothing to save");
  await page.getByTestId("scene-frames").focus();
  await page.keyboard.press("b");
  await expect(building).toHaveAttribute("aria-pressed", "false");
  await page.keyboard.press("b");
  await page.keyboard.press("b");
  await page.waitForTimeout(1500);
  await expect(building).toHaveAttribute("aria-pressed", "false");
  await page.unrouteAll();
});

test("move mode and build mode are never on together", async ({ page }) => {
  const scene = page.getByTestId("scene");
  const building = page.getByTestId("scene-build");
  const moveArm = page.getByTestId("scene-move-arm");
  await treeRow(page, "arm1").click();
  await page.getByTestId("scene-frames").focus();

  // Moving the arm, then building, leaves move mode.
  await page.keyboard.press("e");
  await expect(scene).toHaveAttribute("data-move", "arm1");
  await page.keyboard.press("b");
  await expect(building).toHaveAttribute("aria-pressed", "true");
  await expect(scene).not.toHaveAttribute("data-move", /./);
  await expect(moveArm).toHaveAttribute("aria-pressed", "false");
  // Enter plans nothing in build mode.
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("move-goal")).toHaveCount(0);
  await expect(page.getByTestId("plan-panel")).toHaveCount(0);

  // Moving the arm leaves build mode, which has nothing unsaved.
  await page.keyboard.press("e");
  await expect(scene).toHaveAttribute("data-move", "arm1");
  await expect(building).toHaveAttribute("aria-pressed", "false");
  await page.screenshot({ path: "test-results/build-and-move-modes.png" });

  // With a change not saved, the arm waits: the scene shows frames the machine has not.
  await page.keyboard.press("b");
  await page.keyboard.press("o");
  await expect(unsaved(page)).toHaveText("1 change not saved");
  await treeRow(page, "arm1").click();
  await page.getByTestId("scene-frames").focus();
  // Leaving build mode keeps the change.
  await page.keyboard.press("b");
  await expect(building).toHaveAttribute("aria-pressed", "false");
  await expect(unsaved(page)).toHaveText("1 change not saved");
  await expect(moveArm).toHaveAttribute("aria-disabled", "true");
  await expect(moveArm).toHaveAttribute(
    "title",
    /Save or discard build mode's changes first/,
  );
  await page.keyboard.press("e");
  // Clicked anyway, past Playwright's own wait for a control that is not disabled.
  await moveArm.click({ force: true });
  await expect(scene).not.toHaveAttribute("data-move", /./);
  await expect(page.getByTestId("move-goal")).toHaveCount(0);
  await page.screenshot({
    path: "test-results/build-and-move-modes-unsaved.png",
  });
});

test("offers no build mode while a recording plays back", async ({ page }) => {
  const recordings = page.getByTestId("recordings");
  await recordings.click();
  await page.getByLabel("Name of the recording").fill("build run");
  await page.getByRole("button", { name: "Record", exact: true }).click();
  await expect(recordings).toHaveAttribute("data-recording", "named");
  await page.waitForTimeout(1500);
  await page.getByRole("button", { name: "End recording" }).click();
  await expect(recordings).not.toHaveAttribute("data-recording", "named");

  await page
    .getByRole("button", { name: "Play back build run" })
    .first()
    .click();
  await expect(page.getByTestId("playback")).toContainText("Playing back");
  await page
    .getByRole("navigation", { name: "Places" })
    .getByRole("link", { name: "Scene", exact: true })
    .click();
  await expect(treeRow(page, "ball")).toBeVisible({ timeout: 30_000 });

  await expect(page.getByTestId("scene-build")).toHaveCount(0);
  await page.getByTestId("scene-frames").focus();
  await page.keyboard.press("b");
  await expect(page.getByTestId("build-bar")).toHaveCount(0);
});
