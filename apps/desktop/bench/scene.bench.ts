/**
 * How fast the Scene is with a large machine: frame time, pick time and time to the
 * first frame.
 *
 * Starts a viam-server of its own with a fake UR5e arm and gripper, three fake cameras
 * whose clouds are 921,600 points each, and 120 more parts with a frame and a box,
 * nested twelve chains deep, so the machine has more than 125 frames. A program draws
 * 40 boxes and a cloud of 200,000 points. While the arm is told to move 20 times a
 * second, it records, through the production build:
 *
 * - **first frame**: from the click on Scene in the sidebar to the first frame the
 *   scene draws, three times, the first with three.js not yet fetched;
 * - **live**: the gaps between the browser's frames while the arm moves and the
 *   clouds arrive, and the scene's own work per frame (the CPU's part);
 * - **turning**: the same while the view is dragged round without a pause;
 * - **playing**: the same while the scene plays on from a moment in the past, and how
 *   long a click on Pause and Play takes to be answered, from the click to the frame
 *   that shows it;
 * - **GPU**: opened with `measure=scene`, each draw waits for the GPU, so the scene's
 *   time per frame is the whole cost of drawing it;
 * - **pick**: from releasing the pointer over a part to the animation frame in which
 *   it is shown as selected, clicking one part after another;
 * - **goal dragged**: the gaps between frames while move mode's goal for the arm's end
 *   is dragged up and down without a pause, its numbers and gripper following;
 * - **plan shown**: from letting go of a drag of the goal to the frame that draws the
 *   plan made for it, a few times, at the load at the time.
 *
 * Settings are in `playwright.scene-bench.config.ts`. Results are printed as a table
 * and saved under `bench-results/`.
 */

import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { loadavg, tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import * as THREE from "three";
import { dots, draw, marker } from "../e2e/draw-calls";
import { Rolling } from "../src/components/trace-panel/stats";
import { DataLink } from "../src/lib/datalink/client";
import { eyeOf } from "../src/lib/scene/view";

const ENGINE = { url: "ws://127.0.0.1:4799", token: "scene-bench" };
const PAGE = "/?port=4799&token=scene-bench";
const PORT = 18114;
const ADDRESS = `localhost:${PORT}`;
const DRAW_PORT = 13034;
const FRAMES = Number(process.env.BENCH_FRAMES ?? 120);
const CAMERAS = Number(process.env.BENCH_CAMERAS ?? 3);
const DRAWN = Number(process.env.BENCH_DRAWN ?? 40);
const DRAWN_POINTS = Number(process.env.BENCH_DRAWN_POINTS ?? 200_000);
const ARM_HZ = Number(process.env.BENCH_ARM_HZ ?? 20);
const PHASE_MS = Number(process.env.BENCH_PHASE_S ?? 10) * 1000;
/** A frame later than this, in milliseconds, missed a 60 Hz display's next refresh. */
const LATE_MS = 25;
/** How many chains the extra parts hang in. */
const CHAINS = 12;
/** The scene's field of view, top to bottom, in degrees (`FOV` in the renderer). */
const FOV = 40;

let viamServer: ChildProcess | null = null;
let moving = false;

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

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

/** The benchmark's machine: an arm on the world, cameras around it, chains of parts. */
function machineConfig() {
  const components: unknown[] = [
    {
      name: "arm1",
      api: "rdk:component:arm",
      model: "rdk:builtin:fake",
      attributes: { "arm-model": "ur5e" },
      frame: { parent: "world", translation: { x: 0, y: 0, z: 0 } },
    },
    {
      name: "gripper1",
      api: "rdk:component:gripper",
      model: "rdk:builtin:fake",
      frame: {
        parent: "arm1",
        translation: { x: 0, y: 0, z: 50 },
        geometry: { type: "capsule", r: 20, l: 100 },
      },
    },
  ];
  for (let c = 0; c < CAMERAS; c++) {
    const turn = (c / CAMERAS) * 2 * Math.PI;
    components.push({
      name: `cam${c + 1}`,
      api: "rdk:component:camera",
      model: "rdk:builtin:fake",
      frame: {
        parent: "world",
        translation: {
          x: Math.round(900 * Math.cos(turn)),
          y: Math.round(900 * Math.sin(turn)),
          z: 1200,
        },
        orientation: {
          type: "ov_degrees",
          value: { x: 0, y: 0, z: -1, th: 0 },
        },
        geometry: { type: "box", x: 60, y: 40, z: 30 },
      },
    });
  }
  const perChain = Math.ceil(FRAMES / CHAINS);
  for (let i = 0; i < FRAMES; i++) {
    const chain = i % CHAINS;
    const link = Math.floor(i / CHAINS);
    const turn = (chain / CHAINS) * 2 * Math.PI;
    components.push({
      name: `part${chain}-${link}`,
      api: "rdk:component:generic",
      model: "rdk:builtin:fake",
      frame: {
        parent: link === 0 ? "world" : `part${chain}-${link - 1}`,
        translation:
          link === 0
            ? {
                x: Math.round(1400 * Math.cos(turn)),
                y: Math.round(1400 * Math.sin(turn)),
                z: 0,
              }
            : { x: 0, y: 0, z: Math.round(800 / perChain) },
        orientation: {
          type: "ov_degrees",
          value: { x: 0, y: 0, z: 1, th: 10 },
        },
        geometry: { type: "box", x: 50, y: 50, z: 30 },
      },
    });
  }
  return { network: { bind_address: ADDRESS }, components };
}

test.beforeAll(async () => {
  const dir = mkdtempSync(path.join(tmpdir(), "disrupt-bench-scene-"));
  const configFile = path.join(dir, "viam.json");
  writeFileSync(configFile, JSON.stringify(machineConfig()));
  viamServer = spawn(
    process.env.VIAM_SERVER ?? "viam-server",
    ["-config", configFile],
    { stdio: "ignore" },
  );
  await expect.poll(() => listening(PORT), { timeout: 120_000 }).toBe(true);
});

test.afterAll(async () => {
  moving = false;
  await engine(async (link) => {
    await link.clearDrawings();
    await link.disconnectMachine();
  }).catch(() => undefined);
  viamServer?.kill("SIGTERM");
});

/** Tells the arm to move, `ARM_HZ` times a second, until `moving` is false. */
async function keepArmMoving() {
  const link = await DataLink.connect(ENGINE);
  moving = true;
  const started = performance.now();
  try {
    while (moving) {
      const t = (performance.now() - started) / 1000;
      const swing = 30 * Math.sin(t * 1.5);
      await link
        .control("arm1", {
          do: "arm_joints",
          positions: [swing, -70 + swing / 2, 80, -100, -90, swing],
        })
        .catch(() => undefined);
      await new Promise((done) => setTimeout(done, 1000 / ARM_HZ));
    }
  } finally {
    link.close();
  }
}

const sceneLink = (page: Page) =>
  page
    .getByRole("navigation", { name: "Places" })
    .getByRole("link", { name: "Scene", exact: true });

/** The time from the next click on Scene to the first frame the scene draws. */
async function timeToFirstFrame(page: Page): Promise<number> {
  await page.goto(`${PAGE}#/timeline`);
  await expect(sceneLink(page)).toBeVisible({ timeout: 60_000 });
  await page.evaluate(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__firstFrame = new Promise<number>((resolve) => {
      const onClick = (event: Event) => {
        const link = (event.target as Element).closest('a[href$="#/scene"]');
        if (!link) return;
        document.removeEventListener("click", onClick, true);
        const t0 = performance.now();
        const check = () => {
          const view = document.querySelector<HTMLElement>(
            '[data-testid="scene-view"]',
          );
          if (view && Number(view.dataset.drawn ?? 0) >= 1) {
            resolve(performance.now() - t0);
            return;
          }
          requestAnimationFrame(check);
        };
        check();
      };
      document.addEventListener("click", onClick, true);
    });
  });
  await sceneLink(page).click();
  return page.evaluate(
    () => (window as unknown as Record<string, Promise<number>>).__firstFrame,
  );
}

interface Gaps {
  p50: number;
  p95: number;
  p99: number;
  late: number;
  /** Milliseconds of each frame the page's main thread was busy, on average. */
  busyPerFrame: number;
}

/**
 * Records the gaps between the browser's frames for `ms`, while `during` runs, and how
 * busy the main thread is: a message passed to itself without a pause runs whenever
 * the thread is free, so the gaps of more than 2 ms between its runs are time taken by
 * something else (scripts, layout, drawing).
 */
async function frameGaps(
  page: Page,
  ms: number,
  during?: () => Promise<void>,
): Promise<Gaps> {
  await page.evaluate(() => {
    const w = window as unknown as Record<string, unknown>;
    const record = { gaps: [] as number[], on: true, busy: 0 };
    w.__gaps = record;
    const channel = new MessageChannel();
    let ran = performance.now();
    channel.port1.onmessage = () => {
      const now = performance.now();
      if (now - ran > 2) record.busy += now - ran;
      ran = now;
      if (record.on) channel.port2.postMessage(0);
      else channel.port1.close();
    };
    channel.port2.postMessage(0);
    let last = performance.now();
    const loop = (now: number) => {
      record.gaps.push(now - last);
      last = now;
      if (record.on) requestAnimationFrame(loop);
    };
    requestAnimationFrame((now) => {
      last = now;
      requestAnimationFrame(loop);
    });
  });
  const done = new Promise((resolve) => setTimeout(resolve, ms));
  if (during) await Promise.all([done, during()]);
  else await done;
  const { gaps, busy } = await page.evaluate(() => {
    const record = (window as unknown as Record<string, unknown>).__gaps as {
      gaps: number[];
      on: boolean;
      busy: number;
    };
    record.on = false;
    return record;
  });
  const rolling = new Rolling(gaps.length);
  for (const gap of gaps) rolling.add(gap);
  return {
    p50: rolling.percentile(50) ?? Number.NaN,
    p95: rolling.percentile(95) ?? Number.NaN,
    p99: rolling.percentile(99) ?? Number.NaN,
    late: (100 * gaps.filter((gap) => gap > LATE_MS).length) / gaps.length,
    busyPerFrame: busy / Math.max(gaps.length, 1),
  };
}

/** What the scene says of its own drawing, from the attributes it keeps on its view. */
async function sceneSays(page: Page) {
  return page.getByTestId("scene-view").evaluate((view: HTMLElement) => ({
    drawn: Number(view.dataset.drawn ?? 0),
    drawP50: Number(view.dataset.drawP50 ?? Number.NaN),
    drawP95: Number(view.dataset.drawP95 ?? Number.NaN),
    drawCalls: Number(view.dataset.drawCalls ?? Number.NaN),
  }));
}

/** Drags the view round in small steps until `ms` have passed. */
async function turnTheView(page: Page, ms: number) {
  const box = await page.getByTestId("scene-view").boundingBox();
  if (!box) throw new Error("no scene");
  const y = box.y + box.height / 2;
  let x = box.x + box.width / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  const started = Date.now();
  let step = 6;
  while (Date.now() - started < ms) {
    x += step;
    if (x > box.x + box.width * 0.8 || x < box.x + box.width * 0.2)
      step = -step;
    await page.mouse.move(x, y);
    await page.waitForTimeout(8);
  }
  await page.mouse.up();
}

/** Puts the scene at a moment a third of the way through what the engine holds, playing. */
async function playFromThePast(page: Page) {
  const track = page.getByTestId("scene-track");
  await expect(track).toHaveAttribute("data-newest-ns", /\d/);
  const box = await track.boundingBox();
  if (!box) throw new Error("no strip of time");
  await track.click({ position: { x: box.width / 3, y: box.height / 2 } });
  await expect(page.getByTestId("scene-moment")).toHaveAttribute(
    "data-live",
    "false",
  );
  const play = page.getByTestId("scene-time-play");
  await play.click();
  await expect(play).toHaveAttribute("aria-pressed", "true");
}

/**
 * Clicks Pause and Play in turn while the scene plays, `runs` times each: from the
 * click, as the browser took it, to the first frame after the button says so, and
 * from Playwright's click to its being done, which waits for the button to keep still
 * over two frames as a person's click does not.
 */
async function clickAnswers(page: Page, runs: number) {
  const play = page.getByTestId("scene-time-play");
  const answered: number[] = [];
  const clicked: number[] = [];
  for (let run = 0; run < runs * 2; run++) {
    const pressed = String(run % 2 === 1);
    await play.evaluate((button: HTMLElement) => {
      const w = window as unknown as Record<string, unknown>;
      w.__answer = new Promise<number>((resolve) => {
        const onClick = (event: Event) => {
          button.removeEventListener("click", onClick, true);
          const at = event.timeStamp;
          const was = button.getAttribute("aria-pressed");
          const check = () => {
            if (button.getAttribute("aria-pressed") !== was)
              requestAnimationFrame((now) => resolve(now - at));
            else requestAnimationFrame(check);
          };
          check();
        };
        button.addEventListener("click", onClick, true);
      });
    });
    const started = performance.now();
    await play.click();
    clicked.push(performance.now() - started);
    answered.push(
      await page.evaluate(
        () => (window as unknown as Record<string, Promise<number>>).__answer,
      ),
    );
    await expect(play).toHaveAttribute("aria-pressed", pressed);
    await pause(300);
  }
  return { answered, clicked };
}

/**
 * Puts the arm in move mode, looking at it from the front. E selects the machine's
 * only arm when what is selected is not one; the tree's row for it may be scrolled
 * out of the list among 125 frames.
 */
async function moveMode(page: Page) {
  const view = page.getByTestId("scene-view");
  await view.focus();
  await page.keyboard.press("1");
  await page.keyboard.press("e");
  await expect(page.getByTestId("scene")).toHaveAttribute("data-move", "arm1");
  await expect(view).toHaveAttribute("data-gizmo", /handles/);
}

/** Grabs the goal's z arrow partway along its shaft; gives where, and its way up. */
async function grabZ(page: Page) {
  const view = page.getByTestId("scene-view");
  const box = await view.boundingBox();
  const { at, handles } = JSON.parse(
    (await view.getAttribute("data-gizmo")) ?? "{}",
  ) as { at: [number, number]; handles: Array<[number, number] | null> };
  const tip = handles[2];
  if (!box || !tip) throw new Error("the z arrow is off screen");
  const length = Math.hypot(tip[0] - at[0], tip[1] - at[1]);
  const x = box.x + at[0] + (tip[0] - at[0]) * 0.6;
  const y = box.y + at[1] + (tip[1] - at[1]) * 0.6;
  await page.mouse.move(x, y);
  await page.mouse.down();
  return {
    x,
    y,
    dx: (tip[0] - at[0]) / length,
    dy: (tip[1] - at[1]) / length,
  };
}

/** Drags the goal up and down along z, in small steps, until `ms` have passed. */
async function dragTheGoal(page: Page, ms: number) {
  const { x, y, dx, dy } = await grabZ(page);
  const started = Date.now();
  let along = 0;
  let step = 4;
  while (Date.now() - started < ms) {
    along += step;
    if (Math.abs(along) > 60) step = -step;
    await page.mouse.move(x + dx * along, y + dy * along);
    await page.waitForTimeout(8);
  }
  await page.mouse.up();
}

/** From letting go of a drag of the goal to the plan drawn, `runs` times. */
async function planShownTimes(page: Page, runs: number): Promise<number[]> {
  const view = page.getByTestId("scene-view");
  const times: number[] = [];
  for (let run = 0; run < runs; run++) {
    await view.evaluate((v: HTMLElement) => {
      delete v.dataset.planShownMs;
    });
    const { x, y, dx, dy } = await grabZ(page);
    const along = run % 2 === 0 ? 30 : -30;
    for (let step = 1; step <= 6; step++)
      await page.mouse.move(
        x + (dx * along * step) / 6,
        y + (dy * along * step) / 6,
      );
    await page.mouse.up();
    await expect(view).toHaveAttribute("data-plan-shown-ms", /\d/, {
      timeout: 60_000,
    });
    times.push(Number(await view.getAttribute("data-plan-shown-ms")));
    await page.keyboard.press("Escape");
  }
  return times;
}

/** Where the part at the root of `chain` is in the world, from the machine's configuration. */
function partAt(chain: number, link: number): [number, number, number] {
  const turn = (chain / CHAINS) * 2 * Math.PI;
  const perChain = Math.ceil(FRAMES / CHAINS);
  return [
    Math.round(1400 * Math.cos(turn)),
    Math.round(1400 * Math.sin(turn)),
    link * Math.round(800 / perChain),
  ];
}

/**
 * Clicks one part after another, each a different one, by where the view's camera
 * puts them on screen, and gives the time from each release to the animation frame in
 * which the part picked is shown as selected.
 */
async function pickTimes(page: Page): Promise<{
  times: number[];
  commits: number[];
  missed: number;
  raycasts: number[];
}> {
  const raycasts: number[] = [];
  await page.evaluate(() => {
    const w = window as unknown as Record<string, unknown>;
    const record = {
      times: [] as number[],
      commits: [] as number[],
      missed: 0,
    };
    w.__picks = record;
    const selected = () =>
      document.querySelector('[data-testid="scene-selected-name"]')
        ?.textContent ?? "";
    window.addEventListener(
      "pointerup",
      () => {
        const t0 = performance.now();
        const before = selected();
        // When the page itself changed, before any frame is drawn: what the page's
        // own work costs, apart from waiting for the next frame.
        const observer = new MutationObserver(() => {
          if (selected() === before) return;
          record.commits.push(performance.now() - t0);
          observer.disconnect();
        });
        observer.observe(document.body, {
          childList: true,
          characterData: true,
          subtree: true,
        });
        setTimeout(() => observer.disconnect(), 500);
        const check = () => {
          const now = performance.now();
          if (selected() !== before) {
            record.times.push(now - t0);
            return;
          }
          if (now - t0 > 500) {
            record.missed += 1;
            return;
          }
          requestAnimationFrame(check);
        };
        requestAnimationFrame(check);
      },
      true,
    );
  });
  const view = page.getByTestId("scene-view");
  const box = await view.boundingBox();
  if (!box) throw new Error("no scene");
  const [azimuth, elevation, distance, tx, ty, tz] = (
    (await view.getAttribute("data-orbit")) ?? ""
  )
    .split(" ")
    .map(Number);
  const camera = new THREE.PerspectiveCamera(
    FOV,
    box.width / box.height,
    1,
    1e6,
  );
  camera.up.set(0, 0, 1);
  const [ex, ey, ez] = eyeOf({
    azimuth,
    elevation,
    distance,
    target: [tx, ty, tz],
  });
  camera.position.set(ex, ey, ez);
  camera.lookAt(tx, ty, tz);
  camera.updateMatrixWorld();
  for (let i = 0; i < 24; i++) {
    const chain = (i * 5) % CHAINS;
    const at = new THREE.Vector3(...partAt(chain, 1 + (i % 3))).project(camera);
    const x = ((at.x + 1) / 2) * box.width;
    const y = ((1 - at.y) / 2) * box.height;
    if (x < 2 || y < 2 || x > box.width - 2 || y > box.height - 2) continue;
    await view.click({ position: { x, y } });
    await page.waitForTimeout(200);
    // The raycast alone, where the page says it (the Scene page does; the panel
    // before it did not).
    const ms = Number((await view.getAttribute("data-pick-ms")) ?? Number.NaN);
    if (!Number.isNaN(ms)) raycasts.push(ms);
  }
  await page.waitForTimeout(600);
  const picks = await page.evaluate(
    () =>
      (window as unknown as Record<string, unknown>).__picks as {
        times: number[];
        commits: number[];
        missed: number;
      },
  );
  return { ...picks, raycasts };
}

const median = (values: number[]) => {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.floor(sorted.length / 2)] ?? Number.NaN;
};
const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));
const round = (n: number) => Math.round(n * 10) / 10;

test("the Scene with 125 frames, a moving arm, three clouds and drawings", async ({
  page,
}) => {
  test.setTimeout(900_000);
  const load = [loadavg()[0]];
  await engine(async (link) => {
    await link.connectMachine(ADDRESS);
    await expect
      .poll(
        async () => {
          const status = await link.machine();
          return status.state === "connected"
            ? (status.frames?.frames ?? 0)
            : 0;
        },
        { timeout: 120_000 },
      )
      .toBeGreaterThan(FRAMES);
    await link.clearDrawings();
    for (let i = 0; i < DRAWN; i++) {
      const turn = (i / DRAWN) * 2 * Math.PI;
      await draw(
        DRAW_PORT,
        "AddEntity",
        marker(`drawn ${i}`, 10 + i, {
          x: 600 * Math.cos(turn),
          y: 600 * Math.sin(turn),
          z: 50,
          box: [60, 60, 60],
        }),
      );
    }
    await draw(DRAW_PORT, "AddEntity", dots("sheet", 250, DRAWN_POINTS, 2000));
  });
  const mover = keepArmMoving();

  const firstFrame: number[] = [];
  for (let run = 0; run < 3; run++)
    firstFrame.push(await timeToFirstFrame(page));

  // Long enough for every camera's cloud and the drawn cloud to arrive.
  await pause(4000);
  const before = await sceneSays(page);
  const live = await frameGaps(page, PHASE_MS);
  const after = await sceneSays(page);
  load.push(loadavg()[0]);
  await playFromThePast(page);
  const playing = await frameGaps(page, PHASE_MS);
  const answers = await clickAnswers(page, 5);
  await page.getByTestId("scene-time-live").click();
  await expect(page.getByTestId("scene-moment")).toHaveAttribute(
    "data-live",
    "true",
  );
  load.push(loadavg()[0]);
  const turning = await frameGaps(page, PHASE_MS / 2, () =>
    turnTheView(page, PHASE_MS / 2),
  );
  const turned = await sceneSays(page);
  const picks = await pickTimes(page);
  load.push(loadavg()[0]);
  await moveMode(page);
  const dragging = await frameGaps(page, PHASE_MS / 2, () =>
    dragTheGoal(page, PHASE_MS / 2),
  );
  const dragged = await sceneSays(page);
  // Planned with the arm held still: a plan starts where the arm stands.
  moving = false;
  await mover;
  const planShown = await planShownTimes(page, 6);
  load.push(loadavg()[0]);
  const moverAgain = keepArmMoving();

  await page.goto(`${PAGE}&measure=scene#/scene`);
  await expect(page.getByTestId("scene-view")).toHaveAttribute(
    "data-drawn",
    /\d/,
    { timeout: 60_000 },
  );
  await pause(4000);
  await frameGaps(page, PHASE_MS);
  const gpu = await sceneSays(page);
  load.push(loadavg()[0]);
  moving = false;
  await moverAgain;

  const pickRolling = new Rolling(Math.max(1, picks.times.length));
  for (const time of picks.times) pickRolling.add(time);
  const results = {
    firstFrameMs: firstFrame.map(round),
    live: {
      gapP50: round(live.p50),
      gapP95: round(live.p95),
      gapP99: round(live.p99),
      latePercent: round(live.late),
      busyPerFrameMs: round(live.busyPerFrame),
      drawsPerSecond: round(((after.drawn - before.drawn) * 1000) / PHASE_MS),
      cpuDrawP50: after.drawP50,
      cpuDrawP95: after.drawP95,
      drawCalls: after.drawCalls,
    },
    playing: {
      gapP50: round(playing.p50),
      gapP95: round(playing.p95),
      gapP99: round(playing.p99),
      latePercent: round(playing.late),
      busyPerFrameMs: round(playing.busyPerFrame),
      clickAnsweredP50: round(median(answers.answered)),
      clickAnsweredMax: round(Math.max(...answers.answered)),
      clickDoneP50: round(median(answers.clicked)),
      clickDoneMax: round(Math.max(...answers.clicked)),
    },
    turning: {
      gapP50: round(turning.p50),
      gapP95: round(turning.p95),
      gapP99: round(turning.p99),
      latePercent: round(turning.late),
      cpuDrawP50: turned.drawP50,
      cpuDrawP95: turned.drawP95,
    },
    goalDragged: {
      gapP50: round(dragging.p50),
      gapP95: round(dragging.p95),
      gapP99: round(dragging.p99),
      latePercent: round(dragging.late),
      cpuDrawP50: dragged.drawP50,
      cpuDrawP95: dragged.drawP95,
    },
    planShownMs: planShown.map(round),
    gpu: {
      drawP50: gpu.drawP50,
      drawP95: gpu.drawP95,
      drawCalls: gpu.drawCalls,
    },
    pick: {
      shown: picks.times.length,
      missed: picks.missed,
      p50: round(pickRolling.percentile(50) ?? Number.NaN),
      p95: round(pickRolling.percentile(95) ?? Number.NaN),
      max: round(Math.max(...picks.times)),
      shownInPageP50: round(median(picks.commits)),
      shownInPageMax: round(Math.max(...picks.commits)),
      raycastMax:
        picks.raycasts.length > 0 ? Math.max(...picks.raycasts) : null,
    },
    loadAverage: load.map(round),
  };
  console.log(JSON.stringify(results, null, 2));
  mkdirSync("bench-results", { recursive: true });
  const file = `bench-results/scene-${new Date().toISOString().replace(/[:.]/g, "-")}.json`;
  writeFileSync(
    file,
    JSON.stringify(
      {
        workload: {
          frames: FRAMES,
          cameras: CAMERAS,
          drawn: DRAWN,
          drawnPoints: DRAWN_POINTS,
          armHz: ARM_HZ,
          phaseMs: PHASE_MS,
        },
        results,
      },
      null,
      2,
    ),
  );
  console.log(`Saved ${file}`);
});
