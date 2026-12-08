import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { treeRow } from "./helpers";

/**
 * The Scene's move mode: the operator selects an arm, drags its end to a pose with the
 * real pointer, sees the plan made when the drag ends, and runs it; Escape drops the
 * goal and Stop ends a run. Against a viam-server these tests start on 18115 with a fake
 * UR5e carrying a gripper, a slab a world state store of Disrupt's module holds
 * (`disrupt:sim:obstacles`) under the arm's end, and a second UR5e on viam-server's
 * simulated driver, which turns its joints at a fifth of a radian a second so a run
 * lasts long enough to stop, and a third on Disrupt's simulated arm
 * (`disrupt:sim:arm`), which, unlike viam-server's own, goes no faster than the speed
 * limit a run is sent with and says what it was sent. Through an engine of their own
 * (`?port=4800&token=move`).
 *
 * The first run on a machine since the page opened is asked about first, in place, so
 * every test that runs a plan presses Run, or Enter, twice.
 */

const ENGINE = { url: "ws://127.0.0.1:4800", token: "move" };
const PAGE = "/?port=4800&token=move&viam=1";
const PORT = 18115;
const MACHINE = `localhost:${PORT}`;
const ROOT = path.resolve(__dirname, "../../..");
const MODULE = path.join(ROOT, "target/robot-module/disrupt-robot-move");

/** Where the arms start, in degrees: bent, end pointing down, away from singularities. */
const BENT = [0, -68.75, 80.21, -103.13, -89.95, 0];
/** Where the slow arm stands, well clear of the first. */
const SLOW_AT = [0, 1400, 0];
/** Where the arm that honours a speed limit stands, clear of both. */
const LIMITED_AT = [0, -1400, 0];

test.describe.configure({ mode: "serial" });

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

const JOINTS = [0, 1, 2, 3, 4, 5].map((i) => `joint${i}`);
const END = ["x", "y", "z"].map((name) => `end/${name}`);

/** The newest value of each of `arm`'s signals named. */
async function readArm(arm: string, names: string[]): Promise<number[]> {
  return engine(async (link) => {
    const catalog = await link.catalog();
    const ids = names.map(
      (name) =>
        catalog.signals.find(
          (s) => s.source === MACHINE && s.name === `${arm}/${name}`,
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

const close = (a: number[], b: number[], within = 1e-6) =>
  a.length === b.length &&
  a.every((v, i) => Math.abs(v - (b[i] ?? 0)) <= within);

/** Puts `arm` at `joints` and waits until it is read there. */
async function armAt(arm: string, joints: number[], timeout = 15_000) {
  await engine((link) =>
    link.control(arm, { do: "arm_joints", positions: joints }),
  );
  await expect
    .poll(async () => close(await readArm(arm, JOINTS), joints, 0.01), {
      timeout,
    })
    .toBe(true);
}

let viamServer: ChildProcess | null = null;
let configFile = "";
/** Where the first arm's end is at `BENT`, in the world, read from viam-server. */
let start = { x: 0, y: 0, z: 0 };

/** Saves the machine's configuration, which viam-server applies. */
function configure(obstacles: object[]) {
  writeFileSync(
    configFile,
    JSON.stringify(
      {
        network: { bind_address: MACHINE },
        modules: [{ type: "local", name: "disrupt", executable_path: MODULE }],
        components: [
          {
            name: "arm1",
            api: "rdk:component:arm",
            model: "rdk:builtin:fake",
            attributes: { "arm-model": "ur5e" },
            frame: { parent: "world" },
          },
          {
            name: "gripper1",
            api: "rdk:component:gripper",
            model: "rdk:builtin:fake",
            frame: {
              parent: "arm1",
              translation: { x: 0, y: 0, z: 40 },
              geometry: { type: "capsule", r: 20, l: 80 },
            },
          },
          {
            name: "slow",
            api: "rdk:component:arm",
            model: "rdk:builtin:simulated",
            attributes: {
              "arm-model": "ur5e",
              speed: 0.2,
              "simulate-time": true,
            },
            frame: {
              parent: "world",
              translation: { x: SLOW_AT[0], y: SLOW_AT[1], z: SLOW_AT[2] },
            },
          },
          {
            name: "limited",
            api: "rdk:component:arm",
            model: "disrupt:sim:arm",
            attributes: { "arm-model": "ur5e" },
            frame: {
              parent: "world",
              translation: {
                x: LIMITED_AT[0],
                y: LIMITED_AT[1],
                z: LIMITED_AT[2],
              },
            },
          },
        ],
        services: [
          {
            name: "seen",
            api: "rdk:service:world_state_store",
            model: "disrupt:sim:obstacles",
            attributes: { obstacles },
          },
        ],
      },
      null,
      2,
    ),
  );
}

/**
 * A slab 300 by 160 mm and 40 thick, 130 to 170 mm under the first arm's end where it
 * starts: clear of the gripper, which reaches 80 mm below the end, and across the
 * straight way to a goal well below it.
 */
const slab = (end: { x: number; y: number; z: number }) => ({
  name: "slab",
  parent: "world",
  translation: { x: end.x, y: end.y, z: end.z - 150 },
  geometry: { type: "box", x: 300, y: 160, z: 40 },
});

test.beforeAll(async () => {
  test.setTimeout(240_000);
  execFileSync("go", ["build", "-o", MODULE, "."], {
    cwd: path.join(ROOT, "modules/robot"),
    stdio: "inherit",
  });
  configFile = path.join(
    mkdtempSync(path.join(tmpdir(), "disrupt-e2e-move-")),
    "viam.json",
  );
  configure([]);
  viamServer = spawn("viam-server", ["-config", configFile], {
    stdio: "ignore",
  });
  await expect.poll(() => listening(PORT), { timeout: 30_000 }).toBe(true);
  await engine(async (link) => {
    await link.connectMachine(MACHINE);
    await expect
      .poll(async () => (await link.machine()).state, { timeout: 30_000 })
      .toBe("connected");
    // With a module to start, viam-server answers before it has made every part.
    await expect
      .poll(
        async () => {
          const { resources } = await link.machine();
          return ["arm1", "slow", "limited", "seen"].every((name) =>
            resources.some((r) => r.name === name),
          );
        },
        { timeout: 30_000 },
      )
      .toBe(true);
  });
  // The slow arm takes its time to get there.
  await armAt("slow", BENT, 60_000);
  await armAt("limited", BENT, 30_000);
  await armAt("arm1", BENT);
  await new Promise((resolve) => setTimeout(resolve, 200));
  const [x, y, z] = await readArm("arm1", END);
  start = { x: x ?? 0, y: y ?? 0, z: z ?? 0 };
  configure([slab(start)]);
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine()).catch(() => {});
  const running = viamServer;
  if (!running || running.exitCode !== null) return;
  // Gone before the next run starts another on the same port.
  const exited = new Promise((resolve) => running.once("exit", resolve));
  running.kill("SIGTERM");
  await exited;
});

const panel = (page: Page) => page.getByTestId("plan-panel");
const view = (page: Page) => page.getByTestId("scene-view");
const goalCard = (page: Page) => page.getByTestId("move-goal");
const goalValue = async (page: Page, name: string) =>
  Number(
    (
      await page
        .getByTestId("move-goal-pose")
        .locator(`input[data-value="${name}"]`)
        .inputValue()
    ).replace("−", "-"),
  );

/** Opens the Scene looking along y at `arm`, selected, and puts it in move mode. */
async function moveMode(page: Page, arm: string) {
  await page.goto(`${PAGE}#/scene`);
  // three.js is fetched the first time the page is shown, which takes a while on a
  // busy computer.
  await expect(page.getByTestId("scene")).toBeVisible({ timeout: 30_000 });
  await expect(treeRow(page, arm)).toBeVisible({ timeout: 30_000 });
  await expect(page.getByTestId("scene-layer-line")).toHaveText(
    "1 obstacle reported by seen",
    { timeout: 30_000 },
  );
  await treeRow(page, arm).click();
  await view(page).focus();
  // From the front, so z runs up the screen, near enough to see the goal and the slab.
  await page.keyboard.press("1");
  await page.keyboard.press("f");
  for (let i = 0; i < 6; i++) await page.keyboard.press("-");
  await page.keyboard.press("e");
  await expect(page.getByTestId("scene")).toHaveAttribute("data-move", arm);
  await expect(page.getByTestId("scene-move-arm")).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await expect(view(page)).toHaveAttribute("data-gizmo", /handles/);
}

/**
 * Drags the gizmo's arrow along `axis` with the real pointer, a few pixels at a time
 * towards (`sign` 1) or away from its tip, until the goal's coordinate on that axis has
 * moved by `by` millimetres or more, then lets go.
 */
async function dragGoal(page: Page, axis: 0 | 1 | 2, by: number) {
  const name = ["x", "y", "z"][axis] ?? "x";
  const from = await goalValue(page, name);
  const { at, handles } = JSON.parse(
    (await view(page).getAttribute("data-gizmo")) ?? "{}",
  ) as { at: [number, number]; handles: Array<[number, number] | null> };
  const tip = handles[axis];
  if (!tip) throw new Error(`the ${name} arrow is off screen`);
  const box = await view(page).boundingBox();
  if (!box) throw new Error("no view");
  // Grabbed partway along its shaft.
  const grab = [at[0] + (tip[0] - at[0]) * 0.6, at[1] + (tip[1] - at[1]) * 0.6];
  const length = Math.hypot(tip[0] - at[0], tip[1] - at[1]);
  if (length < 10) throw new Error(`the ${name} arrow points at the eye`);
  const sign = Math.sign(by);
  const [dx, dy] = [
    (sign * (tip[0] - at[0])) / length,
    (sign * (tip[1] - at[1])) / length,
  ];
  await page.mouse.move(box.x + grab[0], box.y + grab[1]);
  await page.mouse.down();
  for (let step = 1; step <= 300; step++) {
    await page.mouse.move(
      box.x + grab[0] + dx * 4 * step,
      box.y + grab[1] + dy * 4 * step,
    );
    if (Math.abs((await goalValue(page, name)) - from) >= Math.abs(by)) break;
  }
  await page.mouse.up();
}

test("drags the end below a slab, plans around it when let go, and runs it", async ({
  page,
}) => {
  test.setTimeout(120_000);
  await armAt("arm1", BENT);
  await moveMode(page, "arm1");
  // The goal starts where the end is.
  expect(Math.abs((await goalValue(page, "z")) - start.z)).toBeLessThan(0.01);

  await dragGoal(page, 2, -330);

  // The goal is below the slab, and nothing moved while it was dragged.
  const goalZ = await goalValue(page, "z");
  expect(goalZ).toBeLessThan(start.z - 300);
  await expect(panel(page)).toBeVisible({ timeout: 30_000 });
  await expect(goalCard(page)).toHaveAttribute("data-state", "planned");
  const shownMs = Number(await view(page).getAttribute("data-plan-shown-ms"));
  const number = Number(await panel(page).getAttribute("data-plan"));
  const plan = await engine((link) => link.planned(number));
  test.info().annotations.push({
    type: "release to plan shown",
    description: `${shownMs} ms (planned in ${plan.plannedMs.toFixed(0)} ms)`,
  });
  console.log(
    `move mode: release to plan shown ${shownMs} ms, planned in ${plan.plannedMs.toFixed(0)} ms, ${plan.steps.length} steps`,
  );
  // Around the slab, not straight through it, and in the arm's own base.
  expect(plan.steps.length).toBeGreaterThan(2);
  expect(plan.touching).toEqual([]);
  expect(plan.goal.frame).toBeNull();
  expect(plan.goal.pose.z).toBeCloseTo(goalZ, 1);
  await expect(page.getByTestId("plan-line")).toContainText("in arm1's base");
  expect(close(await readArm("arm1", JOINTS), BENT, 0.01)).toBe(true);
  await page.screenshot({ path: "test-results/move-mode-planned.png" });

  // The limit it will run at is shown where it is run, exactly, with its unit.
  await expect(page.getByTestId("plan-limit")).toContainText(
    "Runs at up to 10 °/s a joint.",
  );
  await expect(page.getByTestId("move-limit-speed")).toHaveValue("10");

  // The first Enter on this machine only asks, in place, saying the limit.
  await view(page).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("plan-confirm")).toContainText(
    "First run on this machine since Disrupt opened: no joint will go faster than 10 °/s",
  );
  await expect(page.getByTestId("move-goal-said")).toContainText(
    "First run here: Enter again runs it at up to 10 °/s.",
  );
  await expect(page.getByTestId("plan-run")).toHaveText("Run at 10 °/s");
  await page.waitForTimeout(500);
  expect(close(await readArm("arm1", JOINTS), BENT, 0.01)).toBe(true);
  await page.screenshot({ path: "test-results/move-mode-first-run.png" });

  // Enter again runs it, as the card's Run does, and the goal goes once the arm is there.
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("plan-confirm")).toBeHidden();
  const last = plan.steps.at(-1) ?? [];
  await expect
    .poll(async () => close(await readArm("arm1", JOINTS), last, 0.01), {
      timeout: 15_000,
    })
    .toBe(true);
  await expect(panel(page)).toBeHidden({ timeout: 15_000 });
  await expect(goalCard(page)).toHaveAttribute("data-state", "none");
  const [, , endZ] = await readArm("arm1", END);
  expect(endZ ?? 0).toBeCloseTo(goalZ, 0);
  await page.screenshot({ path: "test-results/move-mode-ran.png" });
});

test("a goal set again while one is being planned shows only the newer plan", async ({
  page,
}) => {
  test.setTimeout(120_000);
  await armAt("arm1", BENT);
  await moveMode(page, "arm1");

  await dragGoal(page, 0, 60);
  const older = await goalValue(page, "x");
  // Dragged again at once, before the first plan has come back.
  await dragGoal(page, 0, 60);

  await expect
    .poll(
      async () =>
        `${await goalCard(page).getAttribute("data-state")}: ${await page
          .getByTestId("move-goal-said")
          .textContent()
          .catch(() => "")}`,
      { timeout: 30_000 },
    )
    .toMatch(/^planned/);
  const number = Number(await panel(page).getAttribute("data-plan"));
  const plan = await engine((link) => link.planned(number));
  // Not the older goal's plan, which is 60 mm away.
  expect(Math.abs(plan.goal.pose.x - older)).toBeGreaterThan(30);
  // The goal's numbers are written at the next frame, which may come after the
  // release on a busy computer, so they are waited for rather than read at once.
  await expect
    .poll(async () => Math.abs((await goalValue(page, "x")) - plan.goal.pose.x))
    .toBeLessThan(0.05);
});

test("Escape drops the goal and its plan, then leaves move mode", async ({
  page,
}) => {
  test.setTimeout(120_000);
  await armAt("arm1", BENT);
  await moveMode(page, "arm1");
  await dragGoal(page, 0, 80);
  await expect(panel(page)).toBeVisible({ timeout: 30_000 });
  await expect(page.getByTestId("move-goal-drop")).toBeVisible();

  await page.keyboard.press("Escape");

  await expect(panel(page)).toBeHidden();
  await expect(goalCard(page)).toHaveAttribute("data-state", "none");
  await expect(page.getByTestId("move-goal-drop")).toBeHidden();
  // The goal's numbers are where the end is again.
  await expect
    .poll(async () => Math.abs((await goalValue(page, "x")) - start.x))
    .toBeLessThan(0.01);
  expect(close(await readArm("arm1", JOINTS), BENT, 0.01)).toBe(true);

  await page.keyboard.press("Escape");
  await expect(page.getByTestId("scene")).not.toHaveAttribute("data-move", /./);
  await expect(page.getByTestId("scene-move-arm")).toHaveAttribute(
    "aria-pressed",
    "false",
  );
});

test("a goal out of reach says why, at the goal", async ({ page }) => {
  test.setTimeout(120_000);
  await armAt("arm1", BENT);
  await moveMode(page, "arm1");
  // Typed rather than dragged: two metres out, past the arm's reach.
  const x = page.locator("#move-goal-x");
  await x.fill("-2600");
  await x.press("Enter");

  const said = page.getByTestId("move-goal-label");
  await expect(said).toContainText("asked for a pose too far", {
    timeout: 30_000,
  });
  // Kept in the view, though the goal is far to its left.
  const label = await said.boundingBox();
  const shown = await view(page).boundingBox();
  expect(label && shown && label.x >= shown.x - 1).toBe(true);
  await expect(goalCard(page)).toHaveAttribute("data-state", "failed");
  await expect(panel(page)).toBeHidden();
  await page.screenshot({ path: "test-results/move-mode-out-of-reach.png" });
});

test("Stop ends a run started from move mode", async ({ page }) => {
  test.setTimeout(180_000);
  await armAt("slow", BENT, 60_000);
  await moveMode(page, "slow");
  // Towards its base, which bends the shoulder and elbow a fair way.
  await dragGoal(page, 0, 200);
  await expect(panel(page)).toBeVisible({ timeout: 30_000 });
  const number = Number(await panel(page).getAttribute("data-plan"));
  const plan = await engine((link) => link.planned(number));
  const last = plan.steps.at(-1) ?? [];

  // Once to be asked, once to run.
  await page.getByTestId("plan-run").click();
  await expect(page.getByTestId("plan-confirm")).toBeVisible();
  await page.getByTestId("plan-run").click();
  await expect
    .poll(async () => close(await readArm("slow", JOINTS), BENT, 0.5), {
      timeout: 10_000,
    })
    .toBe(false);
  await page.keyboard.press("Meta+Period");

  await expect(page.getByTestId("stop-said")).toContainText("Stopped");
  await expect(page.getByTestId("plan-outcome")).toBeVisible({
    timeout: 15_000,
  });
  // Stopped where it was, short of the goal, and staying there.
  const stoppedAt = await readArm("slow", JOINTS);
  await page.waitForTimeout(1000);
  expect(close(await readArm("slow", JOINTS), stoppedAt, 0.05)).toBe(true);
  expect(close(stoppedAt, last, 0.5)).toBe(false);
  await page.screenshot({ path: "test-results/move-mode-stopped.png" });
});

test("the speed limit is changed where a plan is run, and the arm is sent it", async ({
  page,
}) => {
  test.setTimeout(180_000);
  await armAt("limited", BENT, 30_000);
  await moveMode(page, "limited");
  const speed = page.getByTestId("move-limit-speed");
  await expect(speed).toHaveValue("10");

  // Out of range: refused, saying why, and the limit stands.
  await speed.fill("500");
  await speed.press("Enter");
  await expect(page.getByTestId("move-limit-problem")).toHaveText(
    "Type a speed from 0.1 to 180 °/s.",
  );
  expect((await engine((link) => link.moveLimit())).speedDegS).toBe(10);
  // Escape puts back the limit as it stands.
  await speed.press("Escape");
  await expect(speed).toHaveValue("10");

  await speed.fill("12.5");
  await speed.press("Enter");
  await expect
    .poll(async () => (await engine((link) => link.moveLimit())).speedDegS)
    .toBe(12.5);
  await expect(speed).toHaveValue("12.5");
  await expect(page.getByTestId("move-limit-problem")).toBeHidden();

  await dragGoal(page, 2, -60);
  await expect(panel(page)).toBeVisible({ timeout: 30_000 });
  await expect(page.getByTestId("plan-limit")).toContainText(
    "Runs at up to 12.5 °/s a joint.",
  );
  const number = Number(await panel(page).getAttribute("data-plan"));
  const plan = await engine((link) => link.planned(number));
  await page.getByTestId("plan-run").click();
  await expect(page.getByTestId("plan-run")).toHaveText("Run at 12.5 °/s");
  await page.screenshot({ path: "test-results/move-mode-limit.png" });
  await page.getByTestId("plan-run").click();

  const last = plan.steps.at(-1) ?? [];
  await expect
    .poll(async () => close(await readArm("limited", JOINTS), last, 0.01), {
      timeout: 60_000,
    })
    .toBe(true);
  // What the arm's driver was sent with the run.
  const sent = (await engine((link) =>
    link.doCommand("limited", { last_move: true }),
  )) as { last_move: Record<string, number> };
  // viam-server hands the driver radians, which it turns back into degrees.
  expect(sent.last_move.asked_speed_degs_per_sec).toBeCloseTo(12.5, 9);
  expect(sent.last_move.asked_acceleration_degs_per_sec2).toBeCloseTo(25, 9);

  // Kept by the engine for this machine: a page opened now shows it.
  await page.reload();
  await expect(page.getByTestId("scene")).toBeVisible({ timeout: 30_000 });
  await treeRow(page, "limited").click();
  await view(page).focus();
  await page.keyboard.press("e");
  await expect(page.getByTestId("move-limit-speed")).toHaveValue("12.5");
  // The tests after run at the limit every machine starts at.
  await engine((link) => link.setMoveLimit(10));
});

test("a second run on the same machine goes without asking again", async ({
  page,
}) => {
  test.setTimeout(180_000);
  await armAt("limited", BENT, 30_000);
  await moveMode(page, "limited");
  await dragGoal(page, 2, -40);
  await expect(panel(page)).toBeVisible({ timeout: 30_000 });
  await page.getByTestId("plan-run").click();
  await page.getByTestId("plan-run").click();
  await expect(panel(page)).toBeHidden({ timeout: 60_000 });

  await dragGoal(page, 2, 40);
  await expect(panel(page)).toBeVisible({ timeout: 30_000 });
  await page.getByTestId("plan-run").click();

  await expect(page.getByTestId("plan-confirm")).toBeHidden();
  await expect(panel(page)).toBeHidden({ timeout: 60_000 });
});

/**
 * Times a Stop from the page: from the key or the press to the stop leaving for the
 * engine, and to the run's card saying it was stopped, which waits on the arm.
 */
async function timeStop(page: Page, press: () => Promise<void>) {
  await page.evaluate(() => {
    const times = { pressed: 0, sent: 0, said: 0 };
    (window as unknown as { stopTimes: typeof times }).stopTimes = times;
    const mark = () => {
      if (!times.pressed) times.pressed = performance.now();
    };
    window.addEventListener(
      "keydown",
      (event) => {
        if (event.key === ".") mark();
      },
      { capture: true },
    );
    window.addEventListener("pointerdown", mark, { capture: true });
    const send = WebSocket.prototype.send;
    WebSocket.prototype.send = function (data) {
      if (!times.sent && typeof data === "string" && data.includes('"stop"'))
        times.sent = performance.now();
      return send.call(this, data);
    };
    new MutationObserver((_, observer) => {
      if (document.querySelector('[data-testid="plan-outcome"]')) {
        times.said = performance.now();
        observer.disconnect();
      }
    }).observe(document.body, { childList: true, subtree: true });
  });
  await press();
  await expect(page.getByTestId("plan-outcome")).toBeVisible({
    timeout: 15_000,
  });
  return page.evaluate(() => {
    const { pressed, sent, said } = (
      window as unknown as {
        stopTimes: { pressed: number; sent: number; said: number };
      }
    ).stopTimes;
    return { sent: sent - pressed, said: said - pressed };
  });
}

/** Starts a long run of the slow arm from move mode, and waits until it moves. */
async function longRun(page: Page) {
  await armAt("slow", BENT, 60_000);
  await moveMode(page, "slow");
  await dragGoal(page, 0, 200);
  await expect(panel(page)).toBeVisible({ timeout: 30_000 });
  await page.getByTestId("plan-run").click();
  await page.getByTestId("plan-run").click();
  await expect
    .poll(async () => close(await readArm("slow", JOINTS), BENT, 0.5), {
      timeout: 10_000,
    })
    .toBe(false);
}

test("Stop leaves on the press of the button, before it is let go, and from the key", async ({
  page,
}) => {
  test.setTimeout(300_000);
  const stop = page.locator('button[aria-keyshortcuts="Meta+."]');

  await longRun(page);
  const box = await stop.boundingBox();
  if (!box) throw new Error("no Stop button");
  const pressed = await timeStop(page, async () => {
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    // Held, as a hand holds a button: the stop has left before it is let go.
    await expect(page.getByTestId("plan-outcome")).toBeVisible({
      timeout: 15_000,
    });
    await page.mouse.up();
  });

  await longRun(page);
  const keyed = await timeStop(page, () => page.keyboard.press("Meta+Period"));

  const line = (name: string, t: { sent: number; said: number }) =>
    `${name}: stop sent ${t.sent.toFixed(1)} ms after, run said stopped ${t.said.toFixed(1)} ms after`;
  console.log(
    `Stop from the page. ${line("button", pressed)}; ${line("⌘.", keyed)}`,
  );
  test
    .info()
    .annotations.push(
      { type: "Stop button", description: line("press", pressed) },
      { type: "Stop key", description: line("key", keyed) },
    );
  expect(pressed.sent).toBeLessThan(50);
  expect(keyed.sent).toBeLessThan(50);
});

/** Whether anything answers on `port` on this computer. */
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
