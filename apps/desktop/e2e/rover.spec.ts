import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { chooseIn, frameRow, sceneAt, treeRow } from "./helpers";

/**
 * A rover driven from Control and seen moving in the Scene: its frame, what is mounted
 * on it, and the path behind it, live and played back. Against two viam-servers these
 * tests start with Disrupt's simulated rover (`disrupt:sim:base`), which moves exactly
 * as it is told: on 18123 with wheeled odometry (`disrupt:sim:odometry`) and a camera
 * on it, the machine's only base and only source; on 18124 with odometry and a GPS
 * neither of which says which base it is on, so the person chooses. Through an engine
 * these tests have to themselves (`?port=4804&token=rover`), which records into a
 * folder of its own.
 */

const ENGINE = { url: "ws://127.0.0.1:4804", token: "rover" };
const PAGE = "/?port=4804&token=rover&viam=1";
const ROVER_PORT = 18123;
const CHOICE_PORT = 18124;
const ROVER = `localhost:${ROVER_PORT}`;
const CHOICE = `localhost:${CHOICE_PORT}`;
const ROOT = path.resolve(__dirname, "../../..");
const MODULE = path.join(ROOT, "target/robot-module/disrupt-robot-rover");

/** Where the camera sits on the rover: 200 mm ahead, 300 mm up. */
const CAMERA_ON_ROVER = { x: 0, y: 200, z: 300 };

test.describe.configure({ mode: "serial" });

const servers: ChildProcess[] = [];

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

function listening(port: number): Promise<boolean> {
  return new Promise((resolve) => {
    const socket = createConnection({ host: "127.0.0.1", port });
    socket.once("connect", () => {
      socket.destroy();
      resolve(true);
    });
    socket.once("error", () => resolve(false));
  });
}

async function connectTo(address: string) {
  await engine(async (link) => {
    await link.connectMachine(address);
    await expect
      .poll(async () => (await link.machine()).state, { timeout: 30_000 })
      .toBe("connected");
  });
}

function start(port: number, components: object[]) {
  const configFile = path.join(
    mkdtempSync(path.join(tmpdir(), "disrupt-e2e-rover-")),
    "viam.json",
  );
  writeFileSync(
    configFile,
    JSON.stringify({
      network: { bind_address: `localhost:${port}` },
      modules: [{ type: "local", name: "disrupt", executable_path: MODULE }],
      components,
    }),
  );
  servers.push(
    spawn("viam-server", ["-config", configFile], { stdio: "ignore" }),
  );
}

const machineButton = (page: Page) => page.getByTestId("machine");
const controls = (page: Page) => page.getByTestId("controls");
const said = (page: Page) => page.getByTestId("control-said");
const scenePage = (page: Page) =>
  page
    .getByRole("navigation", { name: "Places" })
    .getByRole("link", { name: "Scene", exact: true });

/** Opens the controls of the rover, from the machine's popover. */
async function controlRover(page: Page) {
  if ((await machineButton(page).getAttribute("data-popup-open")) === null)
    await machineButton(page).click();
  await page.getByRole("button", { name: "Control rover" }).click();
  await expect(controls(page)).toHaveAttribute("data-component", "rover");
}

/** Goes back to the Scene and selects `frame` in the World tree. */
async function inScene(page: Page, frame: string) {
  await scenePage(page).click();
  await expect(page.getByTestId("scene")).toBeVisible({ timeout: 30_000 });
  await frameRow(page, frame).click();
  await expect(page.getByTestId("scene-pose")).toBeVisible();
}

/** Asks the rover for one move on the control panel, and waits for it to finish. */
async function move(
  page: Page,
  mode: "Straight" | "Spin",
  values: Record<string, string>,
) {
  await controls(page)
    .getByRole("group", { name: "What to do" })
    .getByText(mode, { exact: true })
    .click();
  for (const [name, value] of Object.entries(values))
    await controls(page)
      .getByRole("textbox", { name, exact: true })
      .fill(value);
  await page
    .getByRole("button", {
      name: mode === "Spin" ? "Spin" : "Move",
      exact: true,
    })
    .click();
  await expect(said(page)).toContainText(
    `${mode === "Spin" ? "Spin" : "MoveStraight"} finished after`,
    { timeout: 20_000 },
  );
}

/** The selected thing's place in the world, as the inspector writes it. */
async function inspected(page: Page): Promise<{ x: number; y: number }> {
  const pose = page.getByTestId("scene-pose");
  const read = async (axis: string) =>
    // Written with a true minus sign.
    Number(
      (await pose.locator(`[data-value="${axis}"]`).textContent())
        ?.trim()
        .replace("\u2212", "-") ?? Number.NaN,
    );
  return { x: await read("x"), y: await read("y") };
}

/** Waits until the selected thing is within a millimetre of (`x`, `y`). */
async function expectAt(page: Page, x: number, y: number, timeout = 15_000) {
  await expect
    .poll(
      async () => {
        const at = await inspected(page);
        return Math.abs(at.x - x) < 1 && Math.abs(at.y - y) < 1;
      },
      { timeout, message: `at ${x}, ${y}` },
    )
    .toBe(true);
}

const pathPoints = (page: Page) =>
  page
    .getByTestId("scene-notes")
    .locator('[data-layer="driven-paths"]')
    .getAttribute("data-path-points");

test.beforeAll(async () => {
  test.setTimeout(240_000);
  execFileSync("go", ["build", "-o", MODULE, "."], {
    cwd: path.join(ROOT, "modules/robot"),
    stdio: "inherit",
  });
  start(ROVER_PORT, [
    {
      name: "rover",
      api: "rdk:component:base",
      model: "disrupt:sim:base",
      frame: {
        parent: "world",
        geometry: { type: "box", x: 400, y: 500, z: 200 },
      },
    },
    {
      name: "odometry",
      api: "rdk:component:movement_sensor",
      model: "disrupt:sim:odometry",
      attributes: { base: "rover" },
      depends_on: ["rover"],
    },
    {
      name: "cam",
      api: "rdk:component:camera",
      model: "rdk:builtin:fake",
      frame: { parent: "rover", translation: CAMERA_ON_ROVER },
    },
  ]);
  start(CHOICE_PORT, [
    {
      name: "rover",
      api: "rdk:component:base",
      model: "disrupt:sim:base",
      frame: { parent: "world" },
    },
    {
      name: "odometry",
      api: "rdk:component:movement_sensor",
      model: "disrupt:sim:odometry",
      attributes: { base: "rover" },
      depends_on: ["rover"],
    },
    {
      name: "gps",
      api: "rdk:component:movement_sensor",
      model: "disrupt:sim:odometry",
      attributes: { base: "rover", gps: { lat: 40, lng: -74 } },
      depends_on: ["rover"],
    },
  ]);
  for (const port of [ROVER_PORT, CHOICE_PORT])
    await expect.poll(() => listening(port), { timeout: 60_000 }).toBe(true);
  await connectTo(ROVER);
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine()).catch(() => {});
  await Promise.all(
    servers.map((running) => {
      if (running.exitCode !== null) return Promise.resolve();
      // Gone before the next run starts another on the same port.
      const exited = new Promise((resolve) => running.once("exit", resolve));
      running.kill("SIGTERM");
      return exited;
    }),
  );
});

test("drives the rover from Control and sees it, what is on it and its path move in the Scene", async ({
  page,
}) => {
  test.setTimeout(120_000);
  await page.goto(`${PAGE}#/scene`);
  await expect(page.getByTestId("scene")).toBeVisible({ timeout: 30_000 });
  await frameRow(page, "rover").click();
  const placed = page.getByTestId("scene-placed-by");
  await expect(placed.getByRole("combobox", { name: "Placed by" })).toHaveText(
    "odometry",
    { timeout: 30_000 },
  );
  await expect(page.getByTestId("scene-placed-why")).toHaveText(
    "The machine's only base and only source.",
  );
  await expectAt(page, 0, 0);

  // Forwards is +y; a quarter turn left, and forwards is -x.
  await controlRover(page);
  await move(page, "Straight", { Distance: "600", Speed: "600" });
  await move(page, "Spin", { "Angle left": "90", Speed: "180" });
  await move(page, "Straight", { Distance: "400", Speed: "600" });

  await inScene(page, "rover");
  await expectAt(page, -400, 600);
  // The camera rides on it, 200 mm ahead of it, which is now -x.
  await frameRow(page, "cam").click();
  await expectAt(page, -400 - CAMERA_ON_ROVER.y, 600);
  // The path it drove is drawn behind it, and listed.
  await expect
    .poll(async () => Number(await pathPoints(page)), { timeout: 15_000 })
    .toBeGreaterThan(2);
  await expect(treeRow(page, "rover").last()).toBeVisible();
  await page.screenshot({ path: "test-results/rover-driven.png" });
});

test("plays a drive back, with the rover where it was at each moment", async ({
  page,
}) => {
  test.setTimeout(150_000);
  await page.goto(`${PAGE}#/scene`);
  await expect(page.getByTestId("scene")).toBeVisible({ timeout: 30_000 });
  await frameRow(page, "rover").click();
  await expect(page.getByTestId("scene-pose")).toBeVisible();
  const before = await inspected(page);

  const recordings = page.getByTestId("recordings");
  await recordings.click();
  await page.getByLabel("Name of the recording").fill("rover drive");
  await page.getByRole("button", { name: "Record", exact: true }).click();
  await expect(recordings).toHaveAttribute("data-recording", "named");
  await scenePage(page).click();
  const startedMs = Date.now();
  await new Promise((done) => setTimeout(done, 1500));
  // Facing -x, so forwards is -x.
  await controlRover(page);
  await move(page, "Straight", { Distance: "500", Speed: "500" });
  await inScene(page, "rover");
  await expectAt(page, before.x - 500, before.y);
  await new Promise((done) => setTimeout(done, 1500));
  const endedMs = Date.now();
  await recordings.click();
  await page.getByRole("button", { name: "End recording" }).click();
  await expect(recordings).not.toHaveAttribute("data-recording", "named");

  await page
    .getByRole("button", { name: "Play back rover drive" })
    .first()
    .click();
  await expect(page.getByTestId("playback")).toContainText("Playing back");
  await scenePage(page).click();
  await expect(page.getByTestId("scene-frames")).toContainText("rover", {
    timeout: 30_000,
  });
  await frameRow(page, "rover").click();
  // What placed it is said, and cannot be changed in a recording.
  await expect(page.getByTestId("scene-placed-by")).toHaveText(
    "placed by odometry",
  );

  await sceneAt(page, BigInt(startedMs + 500) * 1_000_000n);
  await expectAt(page, before.x, before.y);
  await page.screenshot({ path: "test-results/rover-played-back-before.png" });

  await sceneAt(page, BigInt(endedMs - 500) * 1_000_000n);
  await expectAt(page, before.x - 500, before.y);
  await expect
    .poll(async () => Number(await pathPoints(page)), { timeout: 15_000 })
    .toBeGreaterThan(2);
  await page.screenshot({ path: "test-results/rover-played-back-after.png" });
});

test("asks which source places a base when nothing says, and remembers the choice", async ({
  page,
}) => {
  test.setTimeout(120_000);
  await connectTo(CHOICE);
  await page.goto(`${PAGE}#/scene`);
  await expect(page.getByTestId("scene")).toBeVisible({ timeout: 30_000 });
  await frameRow(page, "rover").click();
  const choose = page.getByRole("combobox", { name: "Placed by" });
  // Both name the base in their configuration, which the app cannot read for a
  // machine reached by its address, and neither is mounted on it.
  await expect(page.getByTestId("scene-placed-why")).toHaveText(
    "Nothing says where it has driven, so it stays where it started.",
    { timeout: 30_000 },
  );
  await expect(choose).toHaveText("nothing");

  await chooseIn(choose, "gps");

  await expect(page.getByTestId("scene-placed-why")).toHaveText(
    "Chosen here, for this machine.",
  );
  await engine((link) =>
    link.control("rover", {
      do: "base_straight",
      distance: 300,
      speed: 600,
    }),
  );
  // A GPS starting facing north: forwards is north, +y.
  await expectAt(page, 0, 300);

  // The engine forgets on every connection; the page tells it again.
  await connectTo(ROVER);
  await connectTo(CHOICE);
  await expect(frameRow(page, "rover")).toBeVisible({ timeout: 30_000 });
  await frameRow(page, "rover").click();
  await expect(choose).toHaveText("gps", { timeout: 30_000 });
  await expect(page.getByTestId("scene-placed-why")).toHaveText(
    "Chosen here, for this machine.",
  );
  await page.screenshot({ path: "test-results/rover-chosen.png" });
  await connectTo(ROVER);
});
