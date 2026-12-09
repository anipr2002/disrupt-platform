import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { DASHBOARDS_SOCKET } from "./dashboards-engine";
import { McpAgent, said } from "./mcp-agent";

/**
 * The Dashboards page: panels of one machine tiled side by side, rearranged, resized,
 * kept and switched between. Against a machine the engine runs from a configuration
 * file on 18127 (so it has a log), with Disrupt's simulated arm (`disrupt:sim:arm`) and
 * rover (`disrupt:sim:base` and `disrupt:sim:odometry`), a camera and a motor, through
 * an engine of its own (`?port=4806&token=dashboards`) that keeps dashboards in a
 * folder made fresh for each run and serves agents on a socket of its own.
 */

const ENGINE = { url: "ws://127.0.0.1:4806", token: "dashboards" };
const PAGE = "/?port=4806&token=dashboards";
const PORT = 18127;
const MACHINE = `localhost:${PORT}`;
const ROOT = path.resolve(__dirname, "../../..");
const MODULE = path.join(ROOT, "target/robot-module/disrupt-robot-dashboards");
const FILE = path.join(
  mkdtempSync(path.join(tmpdir(), "disrupt-e2e-dashboards-machine-")),
  "machine.json",
);

test.describe.configure({ mode: "serial" });

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

test.beforeAll(async () => {
  test.setTimeout(240_000);
  execFileSync("go", ["build", "-o", MODULE, "."], {
    cwd: path.join(ROOT, "modules/robot"),
    stdio: "inherit",
  });
  writeFileSync(
    FILE,
    JSON.stringify(
      {
        network: { bind_address: MACHINE },
        modules: [{ type: "local", name: "disrupt", executable_path: MODULE }],
        components: [
          {
            name: "arm",
            api: "rdk:component:arm",
            model: "disrupt:sim:arm",
            attributes: { "arm-model": "ur5e" },
            frame: { parent: "world" },
          },
          {
            name: "rover",
            api: "rdk:component:base",
            model: "disrupt:sim:base",
            frame: {
              parent: "world",
              translation: { x: 1200, y: 0, z: 0 },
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
            frame: { parent: "world", translation: { x: 0, y: -900, z: 600 } },
          },
          {
            name: "motor",
            api: "rdk:component:motor",
            model: "rdk:builtin:fake",
            attributes: {
              max_rpm: 100,
              encoder: "encoder",
              ticks_per_rotation: 100,
            },
            depends_on: ["encoder"],
          },
          {
            name: "encoder",
            api: "rdk:component:encoder",
            model: "rdk:builtin:fake",
            attributes: { update_rate_msec: 50 },
          },
        ],
      },
      null,
      2,
    ),
  );
  await engine(async (link) => {
    await link.runMachine(FILE);
    await expect
      .poll(async () => (await link.machine()).state, { timeout: 60_000 })
      .toBe("connected");
  });
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine()).catch(() => {});
});

const grid = (page: Page) => page.getByTestId("dashboard-grid");
const panel = (page: Page, kind: string) =>
  page.locator(`[data-testid="dashboard-panel"][data-kind="${kind}"]`);
const tab = (page: Page, id: string) =>
  page.locator(`[data-testid="dashboard-tab"][data-panel-id="${id}"]`);
const panelById = (page: Page, id: string) =>
  page.locator(`[data-testid="dashboard-panel"][data-panel-id="${id}"]`);

/** Where `locator` is on the page. */
async function box(locator: Locator) {
  const found = await locator.boundingBox();
  if (!found) throw new Error("not on the page");
  return found;
}

/** The ids of the panels in each stack, in the order the page lists the stacks. */
async function stacks(page: Page): Promise<string[][]> {
  return page
    .getByTestId("dashboard-stack")
    .evaluateAll((all) =>
      all.map((stack) =>
        [...stack.querySelectorAll('[data-testid="dashboard-tab"]')].map(
          (t) => (t as HTMLElement).dataset.panelId ?? "",
        ),
      ),
    );
}

/** Drags the tab of `id` to `x`, `y` on the page, in steps, as a hand would. */
async function dragTab(page: Page, id: string, x: number, y: number) {
  const from = await box(tab(page, id));
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(from.x + from.width / 2 + 10, from.y + 10, {
    steps: 2,
  });
  await page.mouse.move(x, y, { steps: 8 });
  await page.mouse.up();
}

/** The dashboards the engine keeps for the machine. */
const kept = () => engine((link) => link.dashboards(MACHINE));

async function openDashboards(page: Page) {
  await page.goto(`${PAGE}#/dashboards`);
  await expect(grid(page)).toBeVisible({ timeout: 30_000 });
}

test("offers a machine a dashboard made from what it has, and every panel shows its data", async ({
  page,
}) => {
  test.setTimeout(120_000);
  await openDashboards(page);

  // The Scene over a plot of the arm's joints, a camera over the arm's controls.
  await expect(page.getByTestId("dashboard-switcher")).toContainText(
    "Overview",
    { timeout: 15_000 },
  );
  for (const kind of ["scene", "plot", "camera", "control"])
    await expect(panel(page, kind)).toBeVisible();
  await expect(panel(page, "control").getByTestId("controls")).toHaveAttribute(
    "data-component",
    "arm",
  );
  // Each draws what the machine gives: numbers, a picture, the machine in 3D.
  await expect(
    panel(page, "plot").getByTestId("plot-readout").first(),
  ).toHaveText(/\d/, { timeout: 15_000 });
  await expect(
    panel(page, "camera").getByTestId("camera-panel-picture"),
  ).toHaveAttribute("data-t-ns", /\d+/, { timeout: 15_000 });
  await expect(
    panel(page, "scene").getByTestId("dashboard-scene"),
  ).toHaveAttribute("data-drawn", /\d+/, { timeout: 30_000 });
  // Kept by the engine for the machine, for agents and for the next run.
  const now = await kept();
  expect(now.shown).not.toBeNull();
  expect(now.dashboards).toHaveLength(1);
  await page.screenshot({ path: "test-results/dashboards-offered.png" });
});

test("waits for a machine's frames before offering it a dashboard, so the Scene is in it", async ({
  page,
}) => {
  test.setTimeout(120_000);
  await engine(async (link) => {
    for (const dashboard of (await link.dashboards(MACHINE)).dashboards ?? []) {
      const id = (dashboard as { id?: string }).id;
      if (id) await link.deleteDashboard(MACHINE, id);
    }
  });
  // For its first five seconds on this page, the machine has no frames, as one whose
  // parts are still being built, or whose frames a busy computer has not read yet.
  let until = Number.POSITIVE_INFINITY;
  await page.routeWebSocket(/:4806/, (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((message) => server.send(message));
    server.onMessage((message) => {
      if (
        typeof message === "string" &&
        Date.now() < until &&
        message.includes('"type":"machine"')
      ) {
        const reply = JSON.parse(message);
        if (reply.type === "machine" && reply.frames) {
          reply.frames = { ...reply.frames, frames: 0 };
          socket.send(JSON.stringify(reply));
          return;
        }
      }
      socket.send(message);
    });
  });
  until = Date.now() + 5_000;
  await openDashboards(page);

  await expect(page.getByTestId("dashboard-switcher")).toContainText(
    "Overview",
    { timeout: 30_000 },
  );
  await expect(panel(page, "scene")).toBeVisible();
  await page.unrouteAll();
});

/** A dashboard the tests know: the Scene over a plot at the left, a camera over the arm's controls at the right. */
const KNOWN = {
  id: "known",
  name: "Known",
  layout: {
    kind: "split",
    direction: "row",
    sizes: [0.6, 0.4],
    children: [
      {
        kind: "split",
        direction: "column",
        sizes: [0.6, 0.4],
        children: [
          { kind: "tabs", active: 0, panels: [{ kind: "scene", id: "scene" }] },
          {
            kind: "tabs",
            active: 0,
            panels: [
              {
                kind: "plot",
                id: "plot",
                signals: ["arm/joint0", "arm/joint1"],
              },
            ],
          },
        ],
      },
      {
        kind: "split",
        direction: "column",
        sizes: [0.5, 0.5],
        children: [
          {
            kind: "tabs",
            active: 0,
            panels: [{ kind: "camera", id: "camera", camera: "cam" }],
          },
          {
            kind: "tabs",
            active: 0,
            panels: [{ kind: "control", id: "control", component: "arm" }],
          },
        ],
      },
    ],
  },
};

/** Puts the known dashboard in place, shown, and opens the page on it. */
async function openKnown(page: Page) {
  await engine((link) => link.saveDashboard(MACHINE, KNOWN, true));
  await openDashboards(page);
  await expect(page.getByTestId("dashboards")).toHaveAttribute(
    "data-shown",
    "known",
    { timeout: 15_000 },
  );
  await expect(panelById(page, "control")).toBeVisible();
}

const divider = (page: Page, orientation: "vertical" | "horizontal") =>
  page.locator(
    `[data-testid="dashboard-divider"][aria-orientation="${orientation}"]`,
  );

test("adds a panel from the picker beside the one the keyboard is in, and it shows exact numbers", async ({
  page,
}) => {
  // Wide enough that the plot halves into two readable panels (`LEAST_WIDTH` each)
  // inside the page's inset, rather than taking the new one as a tab.
  await page.setViewportSize({ width: 1440, height: 800 });
  await openKnown(page);
  await panelById(page, "plot").getByTestId("dashboard-plot-body").click();

  await page.getByTestId("add-panel").click();
  const picker = page.getByTestId("panel-picker");
  await picker.locator('[data-kind="readings"]').click();
  await picker.getByLabel("Find signals").fill("joint0");
  await picker
    .getByTestId("picker-signal")
    .filter({ hasText: "arm/joint0" })
    .click();
  await picker.getByRole("button", { name: "Add readings" }).click();

  const readings = panel(page, "readings");
  await expect(readings.getByTestId("dashboard-reading")).toHaveText(/\d/, {
    timeout: 15_000,
  });
  // The plot is wider than tall, so the new panel shares its row, at its right.
  const plot = await box(panelById(page, "plot"));
  const added = await box(readings);
  expect(added.x).toBeGreaterThan(plot.x + plot.width - 2);
  expect(Math.abs(added.y - plot.y)).toBeLessThan(2);
  // Kept: the engine has it within a moment.
  await expect
    .poll(async () =>
      JSON.stringify(
        ((await kept()).dashboards ?? []).find(
          (d) => (d as { id: string }).id === "known",
        ),
      ),
    )
    .toContain('"readings"');
});

test("splits a panel by dropping it on an edge, stacks it by dropping it in the middle, and closes it", async ({
  page,
}) => {
  await openKnown(page);
  const camera = await box(panelById(page, "camera"));

  // The control onto the camera's left edge: a stack of its own, left of the camera.
  await dragTab(page, "control", camera.x + 8, camera.y + camera.height / 2);
  await expect.poll(() => stacks(page)).toContainEqual(["control"]);
  const control = await box(panelById(page, "control"));
  const after = await box(panelById(page, "camera"));
  expect(control.x + control.width).toBeLessThanOrEqual(after.x + 1);
  expect(Math.abs(control.y - after.y)).toBeLessThan(2);

  // The control onto the Scene's middle: a tab in the Scene's stack, shown.
  const scene = await box(panelById(page, "scene"));
  await dragTab(
    page,
    "control",
    scene.x + scene.width / 2,
    scene.y + scene.height / 2,
  );
  await expect.poll(() => stacks(page)).toContainEqual(["scene", "control"]);
  await expect(tab(page, "control")).toHaveAttribute("aria-selected", "true");
  await expect(panelById(page, "scene")).toBeHidden();
  await page.screenshot({ path: "test-results/dashboards-stacked.png" });

  // A tab shows its panel when pressed; Close takes it away and the Scene comes back.
  await tab(page, "scene").click();
  await expect(panelById(page, "scene")).toBeVisible();
  await tab(page, "control").click();
  await page.getByRole("button", { name: "Close arm", exact: true }).click();
  await expect(tab(page, "control")).toHaveCount(0);
  await expect(panelById(page, "scene")).toBeVisible();
  // The camera, left alone in its column, takes the whole of it.
  const right = await box(panelById(page, "camera"));
  const all = await box(grid(page));
  expect(right.y + right.height).toBeGreaterThan(all.y + all.height - 2);
});

test("resizes panels by their divider, never below the least, evens them on a double-click, and from the keyboard", async ({
  page,
}) => {
  await openKnown(page);
  const line = divider(page, "vertical");
  await expect(line).toHaveAttribute("aria-valuenow", "60");
  const before = await box(panelById(page, "camera"));
  const at = await box(line);

  // A quarter of the way down: where it meets the column's own hairline, that one wins.
  const y = at.y + at.height / 4;
  await page.mouse.move(at.x, y);
  await page.mouse.down();
  await page.mouse.move(at.x - 200, y, { steps: 10 });
  // While dragging, the panels move with the pointer before React hears of it.
  expect((await box(panelById(page, "camera"))).width).toBeGreaterThan(
    before.width + 150,
  );
  await page.mouse.up();
  const wider = await box(panelById(page, "camera"));
  expect(wider.width).toBeGreaterThan(before.width + 190);

  // Dragged past the edge, the panel at the right keeps its least width.
  const now = await box(line);
  await page.mouse.move(now.x, y);
  await page.mouse.down();
  await page.mouse.move(now.x + 4000, y, { steps: 10 });
  await page.mouse.up();
  expect((await box(panelById(page, "camera"))).width).toBeGreaterThanOrEqual(
    159,
  );

  await line.dblclick({ position: { x: 0, y: at.height / 4 } });
  await expect(line).toHaveAttribute("aria-valuenow", "50");
  await line.focus();
  await page.keyboard.press("ArrowLeft");
  await expect(line).toHaveAttribute("aria-valuenow", "48");
  await page.keyboard.press("Shift+ArrowRight");
  await expect(line).toHaveAttribute("aria-valuenow", "58");
  // The camera still shows a picture at its new size.
  await expect(
    panelById(page, "camera").getByTestId("camera-panel-picture"),
  ).toBeVisible();
});

test("maximises a panel and back with a key, and moves between panels and panels between stacks with the keyboard", async ({
  page,
}) => {
  await openKnown(page);
  await panelById(page, "scene").getByTestId("dashboard-scene").click();
  await expect(panelById(page, "scene")).toHaveAttribute(
    "data-focused",
    "true",
  );

  await page.keyboard.press("Meta+Shift+Enter");
  const full = await box(panelById(page, "scene"));
  const all = await box(grid(page));
  expect(full.width).toBeGreaterThan(all.width - 2);
  await expect(panelById(page, "camera")).toBeHidden();
  await page.keyboard.press("Meta+Shift+Enter");
  await expect(panelById(page, "camera")).toBeVisible();

  await page.keyboard.press("Alt+ArrowRight");
  await expect(panelById(page, "camera")).toHaveAttribute(
    "data-focused",
    "true",
  );
  await page.keyboard.press("Alt+ArrowDown");
  await expect(panelById(page, "control")).toHaveAttribute(
    "data-focused",
    "true",
  );
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(panelById(page, "plot")).toHaveAttribute("data-focused", "true");

  // Alt+Shift+arrow: into the stack that way, then out of it to that side.
  await page.keyboard.press("Alt+Shift+ArrowUp");
  await expect.poll(() => stacks(page)).toContainEqual(["scene", "plot"]);
  await page.keyboard.press("Alt+Shift+ArrowLeft");
  await expect.poll(() => stacks(page)).toContainEqual(["plot"]);
  const plot = await box(panelById(page, "plot"));
  const scene = await box(panelById(page, "scene"));
  expect(plot.x + plot.width).toBeLessThanOrEqual(scene.x + 1);
});

test("switches, renames, duplicates and deletes dashboards, and finds them kept after a reload", async ({
  page,
}) => {
  await openKnown(page);
  const switcher = page.getByTestId("dashboard-switcher");

  await switcher.click();
  await page.getByRole("menuitem", { name: "New dashboard" }).click();
  await expect(switcher).toContainText("Dashboard");
  await expect(page.getByText("No panels yet.")).toBeVisible();

  await switcher.click();
  await page.getByRole("menuitem", { name: "Rename" }).click();
  await page.getByLabel("Dashboard name").fill("Bench");
  await page.getByLabel("Dashboard name").press("Enter");
  await expect(switcher).toContainText("Bench");
  await switcher.click();
  await page.getByRole("menuitem", { name: "Duplicate" }).click();
  await expect(switcher).toContainText("Bench copy");
  await switcher.click();
  await page.getByRole("menuitem", { name: "Delete", exact: true }).click();
  await page.getByTestId("dashboard-delete-confirm").click();
  await expect(switcher).not.toContainText("Bench copy");

  await switcher.click();
  await page
    .getByTestId("dashboard-choice")
    .filter({ hasText: "Known" })
    .click();
  await expect(panelById(page, "scene")).toBeVisible();

  await page.reload();
  await expect(page.getByTestId("dashboards")).toHaveAttribute(
    "data-shown",
    "known",
  );
  await expect
    .poll(() => stacks(page))
    .toEqual([["scene"], ["plot"], ["camera"], ["control"]]);
  const names = ((await kept()).dashboards ?? []).map(
    (d) => (d as { name: string }).name,
  );
  expect(names).toContain("Bench");
  expect(names).not.toContain("Bench copy");
});

test("shows a dashboard an agent arranges, at once", async ({ page }) => {
  await openKnown(page);
  const agent = await McpAgent.connect(DASHBOARDS_SOCKET);
  try {
    const result = await agent.call("write_dashboard", {
      name: "Agent's log",
      panels: [
        { kind: "log", id: "log" },
        {
          kind: "readings",
          id: "joints",
          signals: ["arm/joint0", "arm/joint1"],
        },
      ],
    });
    expect(said(result)).toContain("Agent's log");
  } finally {
    agent.close();
  }

  await expect(page.getByTestId("dashboard-switcher")).toContainText(
    "Agent's log",
    { timeout: 5_000 },
  );
  // Read from the machine's log over the stretch shown, however much it holds.
  await expect(panel(page, "log").getByTestId("log-count")).toHaveText(
    /logged|\d/,
    { timeout: 15_000 },
  );
  await expect(
    panel(page, "readings").getByTestId("dashboard-reading").first(),
  ).toHaveText(/\d/, { timeout: 15_000 });
  await page.screenshot({ path: "test-results/dashboards-agent.png" });
});

test("every panel follows one moment: the strip's, or the one under the pointer over a plot", async ({
  page,
}) => {
  await engine((link) =>
    link.saveDashboard(
      MACHINE,
      {
        id: "moment",
        name: "Moment",
        layout: {
          kind: "split",
          direction: "row",
          sizes: [0.5, 0.5],
          children: [
            {
              kind: "tabs",
              active: 0,
              panels: [{ kind: "plot", id: "plot", signals: ["arm/joint0"] }],
            },
            {
              kind: "tabs",
              active: 0,
              panels: [
                { kind: "readings", id: "readings", signals: ["arm/joint0"] },
              ],
            },
          ],
        },
      },
      true,
    ),
  );
  await openDashboards(page);
  await expect(page.getByTestId("dashboards")).toHaveAttribute(
    "data-shown",
    "moment",
  );
  const moment = page.getByTestId("dashboard-readings-moment");
  await expect(moment).toHaveText(/\d\d:\d\d:\d\d\.\d{3}/, { timeout: 15_000 });

  // Back to the oldest moment held: the readings go with the strip.
  await page.getByTestId("scene-track").focus();
  await page.keyboard.press("Home");
  await expect(page.getByTestId("scene-time")).toHaveAttribute(
    "data-live",
    "false",
  );
  await expect
    .poll(
      async () =>
        (await moment.textContent()) ===
        (await page.getByTestId("scene-moment").textContent()),
    )
    .toBe(true);

  // Over the plot, the moment under the pointer, which the crosshair marks.
  const body = await box(
    panelById(page, "plot").getByTestId("dashboard-plot-body"),
  );
  await page.mouse.move(body.x + body.width * 0.25, body.y + body.height / 2);
  const crosshair = panelById(page, "plot").getByTestId("dashboard-crosshair");
  await expect(crosshair).toBeVisible();
  const strip = await page.getByTestId("scene-moment").textContent();
  await expect.poll(() => moment.textContent()).not.toBe(strip);
});
