/**
 * How fast a dashboard is: frame time with a Scene, four plots, two cameras and a
 * component's controls all live, and while a divider and a panel are dragged; and the
 * time to switch from one dashboard to another.
 *
 * Starts a viam-server of its own with a fake UR5e arm with a frame, moved 20 times a
 * second, and two fake cameras. Two plots show the arm's joints; two show the engine's
 * four synthetic signals at 1 kHz each. Through the production build it records:
 *
 * - **live**: the gaps between the browser's frames, and the plots' own work per
 *   frame (one canvas for all four) and the Scene's per draw;
 * - **divider dragged**: the same while the hairline between the dashboard's two
 *   columns is dragged to and fro without a pause;
 * - **panel dragged**: the same while a tab is dragged over the other panels, its drop
 *   shown wherever it would land;
 * - **switch**: from the click on another dashboard to the frame that shows it
 *   (`shown`), and to the frame by which every panel has drawn what it shows
 *   (`drawn`): the Scene drawn, each camera's picture and every plot's readings.
 *
 * Settings are in `playwright.dashboard-bench.config.ts`. Results are printed and
 * saved under `bench-results/`.
 */

import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { loadavg, tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { Rolling } from "../src/components/trace-panel/stats";
import { DataLink } from "../src/lib/datalink/client";

const ENGINE = { url: "ws://127.0.0.1:4806", token: "dashboard-bench" };
const PAGE = "/?port=4806&token=dashboard-bench";
const PORT = 18128;
const ADDRESS = `localhost:${PORT}`;
const ARM_HZ = Number(process.env.BENCH_ARM_HZ ?? 20);
const PHASE_MS = Number(process.env.BENCH_PHASE_S ?? 10) * 1000;
/** A frame later than this, in milliseconds, missed a 60 Hz display's next refresh. */
const LATE_MS = 25;
const SWITCHES = 6;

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

const stack = (panel: object) => ({ kind: "tabs", active: 0, panels: [panel] });
const split = (
  direction: "row" | "column",
  sizes: number[],
  children: object[],
) => ({
  kind: "split",
  direction,
  sizes,
  children,
});
const plot = (id: string, signals: string[]) => ({ kind: "plot", id, signals });

/** One Scene, four plots, two cameras and the arm's controls. */
const HEAVY = {
  id: "heavy",
  name: "Heavy",
  layout: split(
    "row",
    [0.6, 0.4],
    [
      split(
        "column",
        [0.55, 0.45],
        [
          stack({ kind: "scene", id: "scene" }),
          split(
            "row",
            [0.5, 0.5],
            [
              stack(
                plot("joints-a", ["arm1/joint0", "arm1/joint1", "arm1/joint2"]),
              ),
              stack(
                plot("joints-b", ["arm1/joint3", "arm1/joint4", "arm1/joint5"]),
              ),
            ],
          ),
        ],
      ),
      split(
        "column",
        [0.3, 0.3, 0.2, 0.2],
        [
          stack({ kind: "camera", id: "cam1", camera: "cam1" }),
          stack({ kind: "camera", id: "cam2", camera: "cam2" }),
          split(
            "row",
            [0.5, 0.5],
            [
              stack(plot("synthetic-a", ["synthetic/0", "synthetic/1"])),
              stack(plot("synthetic-b", ["synthetic/2", "synthetic/3"])),
            ],
          ),
          stack({ kind: "control", id: "control", component: "arm1" }),
        ],
      ),
    ],
  ),
};

/** Two plots and readings: what is switched to and back from. */
const LIGHT = {
  id: "light",
  name: "Light",
  layout: split(
    "row",
    [0.5, 0.5],
    [
      stack(plot("a", ["synthetic/0"])),
      split(
        "column",
        [0.5, 0.5],
        [
          stack(plot("b", ["arm1/joint0"])),
          stack({
            kind: "readings",
            id: "r",
            signals: ["synthetic/1", "arm1/joint1"],
          }),
        ],
      ),
    ],
  ),
};

test.beforeAll(async () => {
  const dir = mkdtempSync(path.join(tmpdir(), "disrupt-bench-dashboard-"));
  const configFile = path.join(dir, "viam.json");
  writeFileSync(
    configFile,
    JSON.stringify({
      network: { bind_address: ADDRESS },
      components: [
        {
          name: "arm1",
          api: "rdk:component:arm",
          model: "rdk:builtin:fake",
          attributes: { "arm-model": "ur5e" },
          frame: { parent: "world" },
        },
        ...[1, 2].map((n) => ({
          name: `cam${n}`,
          api: "rdk:component:camera",
          model: "rdk:builtin:fake",
          frame: {
            parent: "world",
            translation: { x: n === 1 ? 900 : -900, y: 0, z: 1200 },
          },
        })),
      ],
    }),
  );
  viamServer = spawn(
    process.env.VIAM_SERVER ?? "viam-server",
    ["-config", configFile],
    { stdio: "ignore" },
  );
  await expect.poll(() => listening(PORT), { timeout: 120_000 }).toBe(true);
});

test.afterAll(async () => {
  moving = false;
  await engine((link) => link.disconnectMachine()).catch(() => undefined);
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

interface Gaps {
  p50: number;
  p95: number;
  p99: number;
  late: number;
}

/** Records the gaps between the browser's frames for `ms`, while `during` runs. */
async function frameGaps(
  page: Page,
  ms: number,
  during?: () => Promise<void>,
): Promise<Gaps> {
  await page.evaluate(() => {
    const w = window as unknown as Record<string, unknown>;
    const record = { gaps: [] as number[], on: true };
    w.__gaps = record;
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
  const gaps = await page.evaluate(() => {
    const record = (window as unknown as Record<string, unknown>).__gaps as {
      gaps: number[];
      on: boolean;
    };
    record.on = false;
    return record.gaps;
  });
  const rolling = new Rolling(gaps.length);
  for (const gap of gaps) rolling.add(gap);
  return {
    p50: rolling.percentile(50) ?? Number.NaN,
    p95: rolling.percentile(95) ?? Number.NaN,
    p99: rolling.percentile(99) ?? Number.NaN,
    late: (100 * gaps.filter((gap) => gap > LATE_MS).length) / gaps.length,
  };
}

/** What the plots' loop and the Scene panel say of their own work. */
async function workSays(page: Page) {
  const plots = await page
    .getByTestId("dashboard-plots-canvas")
    .evaluate((canvas: HTMLElement) => ({
      p50: Number(canvas.dataset.workP50 ?? Number.NaN),
      p95: Number(canvas.dataset.workP95 ?? Number.NaN),
    }));
  const scene = await page
    .getByTestId("dashboard-scene")
    .evaluate((view: HTMLElement) => ({
      drawn: Number(view.dataset.drawn ?? 0),
      p50: Number(view.dataset.drawP50 ?? Number.NaN),
      p95: Number(view.dataset.drawP95 ?? Number.NaN),
    }))
    .catch(() => null);
  return { plots, scene };
}

/** Drags the hairline between the two columns to and fro until `ms` have passed. */
async function dragDivider(page: Page, ms: number) {
  const line = page.locator(
    '[data-testid="dashboard-divider"][aria-orientation="vertical"]',
  );
  const at = await line.first().boundingBox();
  if (!at) throw new Error("no divider");
  const y = at.y + at.height * 0.2;
  let x = at.x;
  await page.mouse.move(x, y);
  await page.mouse.down();
  const started = Date.now();
  let step = 6;
  while (Date.now() - started < ms) {
    x += step;
    if (x > at.x + 300 || x < at.x - 300) step = -step;
    await page.mouse.move(x, y);
    await page.waitForTimeout(8);
  }
  await page.mouse.up();
}

/** Drags the control's tab over the other panels until `ms` have passed, then lets go with Escape. */
async function dragPanel(page: Page, ms: number) {
  const tab = page.locator(
    '[data-testid="dashboard-tab"][data-panel-id="control"]',
  );
  const from = await tab.boundingBox();
  const grid = await page.getByTestId("dashboard-grid").boundingBox();
  if (!from || !grid) throw new Error("no tab");
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  const started = Date.now();
  let turn = 0;
  while (Date.now() - started < ms) {
    turn += 0.05;
    await page.mouse.move(
      grid.x + grid.width * (0.5 + 0.4 * Math.cos(turn)),
      grid.y + grid.height * (0.5 + 0.4 * Math.sin(turn * 1.3)),
    );
    await page.waitForTimeout(8);
  }
  await page.keyboard.press("Escape");
  await page.mouse.up();
}

/** Switches to the dashboard called `name`, and how long until it was shown and drawn. */
async function switchTo(page: Page, id: string, name: string) {
  await page.getByTestId("dashboard-switcher").click();
  await page.evaluate((target) => {
    const w = window as unknown as Record<string, unknown>;
    w.__switch = new Promise<{ shown: number; drawn: number }>((resolve) => {
      const onClick = (event: Event) => {
        if (
          !(event.target as Element).closest('[data-testid="dashboard-choice"]')
        )
          return;
        document.removeEventListener("click", onClick, true);
        const t0 = performance.now();
        let shown = 0;
        const check = () => {
          const page = document.querySelector<HTMLElement>(
            '[data-testid="dashboards"]',
          );
          if (page?.dataset.shown === target) {
            if (!shown) shown = performance.now() - t0;
            const visible = (selector: string) =>
              [...document.querySelectorAll<HTMLElement>(selector)].filter(
                (e) => e.closest("[data-testid=dashboard-panel]:not([hidden])"),
              );
            const scenes = visible('[data-testid="dashboard-scene"]');
            const cameras = visible('[data-testid="camera-panel-picture"]');
            const readouts = visible('[data-testid="plot-readout"]');
            const ready =
              scenes.every((s) => Number(s.dataset.drawn ?? 0) >= 1) &&
              cameras.every((c) => c.dataset.tNs) &&
              readouts.every((r) => (r.textContent ?? "") !== "");
            if (ready) {
              resolve({ shown, drawn: performance.now() - t0 });
              return;
            }
          }
          requestAnimationFrame(check);
        };
        check();
      };
      document.addEventListener("click", onClick, true);
    });
  }, id);
  await page.getByTestId("dashboard-choice").filter({ hasText: name }).click();
  return page.evaluate(
    () =>
      (
        window as unknown as Record<
          string,
          Promise<{ shown: number; drawn: number }>
        >
      ).__switch,
  );
}

const round = (n: number) => Math.round(n * 10) / 10;
const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));
const gapsOf = (g: Gaps) => ({
  gapP50: round(g.p50),
  gapP95: round(g.p95),
  gapP99: round(g.p99),
  latePercent: round(g.late),
});

test("a dashboard of a Scene, four plots, two cameras and a control panel, live", async ({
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
      .toBeGreaterThan(0);
    await link.saveDashboard(ADDRESS, LIGHT, false);
    await link.saveDashboard(ADDRESS, HEAVY, true);
  });
  const mover = keepArmMoving();

  await page.goto(`${PAGE}#/dashboards`);
  await expect(page.getByTestId("dashboards")).toHaveAttribute(
    "data-shown",
    "heavy",
    {
      timeout: 60_000,
    },
  );
  await expect(page.getByTestId("dashboard-scene")).toHaveAttribute(
    "data-drawn",
    /\d/,
    {
      timeout: 60_000,
    },
  );
  await pause(4000);

  const live = await frameGaps(page, PHASE_MS);
  const liveWork = await workSays(page);
  load.push(loadavg()[0]);
  const divider = await frameGaps(page, PHASE_MS / 2, () =>
    dragDivider(page, PHASE_MS / 2),
  );
  const dividerWork = await workSays(page);
  const panel = await frameGaps(page, PHASE_MS / 2, () =>
    dragPanel(page, PHASE_MS / 2),
  );
  const panelWork = await workSays(page);
  load.push(loadavg()[0]);

  const toLight: { shown: number; drawn: number }[] = [];
  const toHeavy: { shown: number; drawn: number }[] = [];
  for (let n = 0; n < SWITCHES; n++) {
    toLight.push(await switchTo(page, "light", "Light"));
    await pause(1000);
    toHeavy.push(await switchTo(page, "heavy", "Heavy"));
    await pause(1500);
  }
  load.push(loadavg()[0]);
  moving = false;
  await mover;

  const median = (values: number[]) =>
    [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)] ??
    Number.NaN;
  const results = {
    live: { ...gapsOf(live), ...{ work: liveWork } },
    dividerDragged: { ...gapsOf(divider), work: dividerWork },
    panelDragged: { ...gapsOf(panel), work: panelWork },
    switchToLightMs: {
      shownMedian: round(median(toLight.map((s) => s.shown))),
      drawnMedian: round(median(toLight.map((s) => s.drawn))),
      drawnMax: round(Math.max(...toLight.map((s) => s.drawn))),
    },
    switchToHeavyMs: {
      shownMedian: round(median(toHeavy.map((s) => s.shown))),
      drawnMedian: round(median(toHeavy.map((s) => s.drawn))),
      drawnMax: round(Math.max(...toHeavy.map((s) => s.drawn))),
    },
    loadAverage: load.map(round),
  };
  console.log(JSON.stringify(results, null, 2));
  mkdirSync("bench-results", { recursive: true });
  const file = `bench-results/dashboard-${new Date().toISOString().replace(/[:.]/g, "-")}.json`;
  writeFileSync(
    file,
    JSON.stringify(
      { workload: { armHz: ARM_HZ, phaseMs: PHASE_MS }, results },
      null,
      2,
    ),
  );
  console.log(`Saved ${file}`);
});
