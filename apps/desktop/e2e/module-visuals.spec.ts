import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { sceneAt } from "./helpers";

/**
 * What modules publish through world state stores, in the Scene: followed live as it
 * changes, recorded, and played back as it stood at each moment. Against a viam-server
 * these tests start on 18113 with Disrupt's module, whose simulated stores
 * (`disrupt:sim:obstacles`) hold a crate that steps between two places every two
 * seconds, at whole multiples of two seconds by the clock, so which place it was at
 * any moment is known; a post, and a beacon that steps every 2.3 seconds, in a store
 * that cannot stream; and a store that never answers. Through an engine these tests have to themselves
 * (`?port=4798&token=visuals`), which records into a folder of its own.
 */

const ENGINE = { url: "ws://127.0.0.1:4798", token: "visuals" };
const PAGE = "/?port=4798&token=visuals&viam=1";
const PORT = 18113;
const MACHINE = `localhost:${PORT}`;
const ROOT = path.resolve(__dirname, "../../..");
const MODULE = path.join(ROOT, "target/robot-module/disrupt-robot-visuals");

/** Where the table frame is in the world; it is turned a quarter about z. */
const TABLE = [-400, -500, 30];
/** How often the crate steps, in milliseconds. */
const STEP_MS = 2000;
/**
 * How often the beacon, in the store that is polled twice a second, steps: no
 * multiple of half a second, so the polls fall at every point of a step.
 */
const BEACON_STEP_MS = 2300;
/**
 * The crate's two places in the table's frame, and where each is in the world: the
 * table's x is the world's y, and its y the world's -x.
 */
const PLACES = [
  { x: 0, y: 0, z: 100 },
  { x: 300, y: 0, z: 100 },
];
const IN_THE_WORLD = PLACES.map((p) =>
  [TABLE[0] - p.y, TABLE[1] + p.x, TABLE[2] + p.z]
    .map((n) => n.toFixed(1))
    .join(" "),
);

test.describe.configure({ mode: "serial" });

let viamServer: ChildProcess | null = null;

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

/** Which of `PLACES` the crate is at, at `tMs` by the clock. */
const placeAt = (tMs: number) => Math.floor(tMs / STEP_MS) % PLACES.length;

/** The middle of the next step that starts at least `afterMs` from now. */
function middleOfAStep(afterMs: number): number {
  const start = (Math.floor((Date.now() + afterMs) / STEP_MS) + 1) * STEP_MS;
  return start + STEP_MS / 2;
}

const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));
const crate = (page: Page) =>
  page.getByTestId("scene-obstacles").locator('[data-name="crate"]');
const scenePage = (page: Page) =>
  page
    .getByRole("navigation", { name: "Places" })
    .getByRole("link", { name: "Scene", exact: true });

/** Scrubs the Scene's strip of time to the moment `tNs`. */
const pointAt = sceneAt;

test.beforeAll(async () => {
  execFileSync("go", ["build", "-o", MODULE, "."], {
    cwd: path.join(ROOT, "modules/robot"),
    stdio: "inherit",
  });
  const configFile = path.join(
    mkdtempSync(path.join(tmpdir(), "disrupt-e2e-visuals-")),
    "viam.json",
  );
  const store = (name: string, attributes: object) => ({
    name,
    api: "rdk:service:world_state_store",
    model: "disrupt:sim:obstacles",
    attributes,
  });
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
            name: "table",
            api: "rdk:component:generic",
            model: "rdk:builtin:fake",
            frame: {
              parent: "world",
              translation: { x: TABLE[0], y: TABLE[1], z: TABLE[2] },
              orientation: {
                type: "ov_degrees",
                value: { x: 0, y: 0, z: 1, th: 90 },
              },
            },
          },
        ],
        services: [
          store("shelf", {
            obstacles: [
              {
                name: "crate",
                parent: "table",
                translation: PLACES[0],
                geometry: { type: "box", x: 200, y: 150, z: 120 },
                color: { r: 217, g: 119, b: 6 },
                opacity: 0.7,
                path: PLACES,
                every_ms: STEP_MS,
              },
            ],
          }),
          store("old", {
            obstacles: [
              {
                name: "post",
                translation: { x: 300, y: 500, z: 300 },
                geometry: { type: "capsule", r: 40, l: 600 },
              },
              {
                name: "beacon",
                translation: { x: 300, y: -300, z: 50 },
                geometry: { type: "sphere", r: 40 },
                path: [
                  { x: 300, y: -300, z: 50 },
                  { x: 300, y: -300, z: 250 },
                ],
                every_ms: BEACON_STEP_MS,
              },
            ],
            stream: false,
          }),
          store("hung", { obstacles: [], silent: true }),
        ],
      },
      null,
      2,
    ),
  );
  viamServer = spawn("viam-server", ["-config", configFile], {
    stdio: "ignore",
  });
  await expect.poll(() => listening(PORT), { timeout: 30_000 }).toBe(true);
  await engine(async (link) => {
    await link.connectMachine(MACHINE);
    await expect
      .poll(async () => (await link.machine()).state, { timeout: 30_000 })
      .toBe("connected");
  });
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

test("follows a store's obstacle as it moves, and names a store in trouble", async ({
  page,
}) => {
  test.setTimeout(120_000);
  await page.goto(`${PAGE}#/scene`);
  await expect(page.getByTestId("scene")).toBeVisible({ timeout: 30_000 });

  // The crate steps from one place to the other and back, live.
  await expect(crate(page)).toHaveAttribute("data-world", IN_THE_WORLD[0], {
    timeout: 60_000,
  });
  await expect(crate(page)).toHaveAttribute("data-world", IN_THE_WORLD[1], {
    timeout: 5_000,
  });
  await expect(crate(page)).toHaveAttribute("data-world", IN_THE_WORLD[0], {
    timeout: 5_000,
  });
  await expect(crate(page)).toContainText("box 200 × 150 × 120 mm");
  const obstacles = page.getByTestId("scene-obstacles");
  await expect(obstacles).toContainText("shelf holds 1 thing");
  // The store that cannot stream is asked twice a second, and says so quietly.
  await expect(obstacles).toContainText("old holds 2 things");
  const polled = page.getByTestId("scene-obstacles-polled");
  await expect(polled).toHaveText("Asked twice a second: it cannot stream");
  // Why is there when asked for, not in the way.
  await expect(polled).toHaveAttribute("title", /not to stream its changes/);
  await expect(obstacles.locator('[data-name="post"]')).toContainText(
    "capsule 600 mm long, 80 across",
  );
  // The store that never answers is named in red, with why and since when.
  const trouble = page.getByTestId("scene-obstacles-trouble");
  await expect(trouble).toContainText(/hung has not answered since \d/, {
    timeout: 30_000,
  });
  await expect(trouble).toHaveClass(/text-red-600/);
  await page.screenshot({ path: "test-results/module-visuals-live.png" });

  // In the World tree, each store's things under the store, to hide and inspect.
  const tree = page.getByTestId("scene-frames");
  const row = (id: string) =>
    tree.locator(`[role="treeitem"][data-id="${id}"]`);
  await expect(row("g:reported-obstacles/shelf")).toBeVisible();
  await expect(row("g:reported-obstacles/old")).toBeVisible();
  const crateRow = tree.getByRole("treeitem", { name: "crate", exact: true });
  await expect(crateRow).toHaveAttribute("aria-level", "3");
  await crateRow.click();
  await expect(page.getByTestId("scene-selected-name")).toHaveText("crate");
  await expect(page.getByTestId("scene-selected-parent")).toHaveText(
    "on table",
  );
  await expect(page.getByTestId("scene-selected-shape")).toHaveText(
    "box, 200 × 150 × 120 mm",
  );
  await row("g:reported-obstacles/old").hover();
  await page.getByRole("button", { name: "Hide old", exact: true }).click();
  await expect(
    tree.getByRole("treeitem", { name: "post", exact: true }),
  ).toHaveAttribute("data-hidden", "true");
  await expect(crateRow).toHaveAttribute("data-hidden", "false");
  await page.screenshot({ path: "test-results/module-visuals-tree.png" });
  await page.getByRole("button", { name: "Show old", exact: true }).click();
  await page.keyboard.press("Escape");

  // How long a change takes to reach the screen: each thing steps at whole multiples
  // of its step by the clock, which the page shares with the module, so a change seen
  // at a time was made at the last multiple before it. A measurement: written to the
  // test's report, not checked, as this computer is often busy.
  const delays = await page.evaluate(
    async ({ steps, ms }) => {
      const seen: Record<string, number[]> = {};
      const list = document.querySelector('[data-testid="scene-obstacles"]');
      if (!list) return seen;
      const observer = new MutationObserver((changes) => {
        const now = Date.now();
        for (const change of changes) {
          const row = change.target as HTMLElement;
          const name = row.dataset.name ?? "";
          const step = steps[name];
          if (step === undefined || change.oldValue === row.dataset.world)
            continue;
          const times = seen[name] ?? [];
          times.push(now - Math.floor(now / step) * step);
          seen[name] = times;
        }
      });
      observer.observe(list, {
        subtree: true,
        attributes: true,
        attributeFilter: ["data-world"],
        attributeOldValue: true,
      });
      await new Promise((done) => setTimeout(done, ms));
      observer.disconnect();
      return seen;
    },
    {
      steps: { crate: STEP_MS, beacon: BEACON_STEP_MS } as Record<
        string,
        number
      >,
      ms: 24_000,
    },
  );
  const summary = Object.entries(delays).map(([name, ms]) => {
    const sorted = [...ms].sort((a, b) => a - b);
    const at = (q: number) => sorted[Math.round((sorted.length - 1) * q)];
    return `${name}: ${sorted.length} changes, p50 ${at(0.5)} ms, p95 ${at(0.95)} ms, most ${at(1)} ms`;
  });
  console.log(`From a change in the store to the Scene: ${summary.join("; ")}`);
  test.info().annotations.push({
    type: "delay to the Scene",
    description: summary.join("; "),
  });
  expect(delays.crate?.length ?? 0).toBeGreaterThan(5);
  expect(delays.beacon?.length ?? 0).toBeGreaterThan(5);
});

test("records the obstacle's movement and plays it back at each moment", async ({
  page,
}) => {
  test.setTimeout(180_000);
  await page.goto(`${PAGE}#/scene`);
  await expect(page.getByTestId("scene")).toBeVisible({ timeout: 30_000 });
  await expect(crate(page)).toHaveAttribute("data-world", /./, {
    timeout: 60_000,
  });

  const recordings = page.getByTestId("recordings");
  await recordings.click();
  await page.getByLabel("Name of the recording").fill("module visuals");
  await page.getByRole("button", { name: "Record", exact: true }).click();
  await expect(recordings).toHaveAttribute("data-recording", "named");

  // Two moments in the middle of two steps in a row, so the crate was at one place
  // at the first and the other at the second.
  const first = middleOfAStep(500);
  const second = first + STEP_MS;
  await pause(second + STEP_MS - Date.now());
  await page.getByRole("button", { name: "End recording" }).click();
  await expect(recordings).not.toHaveAttribute("data-recording", "named");

  await page
    .getByRole("button", { name: "Play back module visuals" })
    .first()
    .click();
  await expect(page.getByTestId("playback")).toContainText("Playing back");
  await scenePage(page).click();
  await expect(page.getByTestId("scene-frames")).toContainText("table", {
    timeout: 30_000,
  });

  await pointAt(page, BigInt(first) * 1_000_000n);
  await expect(crate(page)).toHaveAttribute(
    "data-world",
    IN_THE_WORLD[placeAt(first)] ?? "",
  );
  await expect(page.getByTestId("scene-obstacles-trouble")).toContainText(
    "hung has not answered since",
  );
  await page.screenshot({
    path: "test-results/module-visuals-played-back-first.png",
  });

  await pointAt(page, BigInt(second) * 1_000_000n);
  await expect(crate(page)).toHaveAttribute(
    "data-world",
    IN_THE_WORLD[placeAt(second)] ?? "",
  );
  await page.screenshot({
    path: "test-results/module-visuals-played-back-second.png",
  });
});
