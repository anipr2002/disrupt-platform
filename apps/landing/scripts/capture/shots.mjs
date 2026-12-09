/**
 * The landing page's cards: each a square cut from the real app's window, in a state a
 * person reaches by opening a source and arranging a dashboard. Nothing is drawn here.
 *
 *   node apps/landing/scripts/capture/shots.mjs <argo.mcap> <rover.mcap> [shot…]
 *
 * The rovers' recordings are written by `rover.py mcap` (the later one with a lead of
 * 2.5 s), and the live rover is `rover.py serve` (`ROVER_BRIDGE`, ws://localhost:8765). Each picture is cut 560 CSS pixels square (the
 * card's size) or larger and scaled down to it, at twice the density, into
 * `public/app/<shot>.webp`. Needs ffmpeg.
 */

import { execFileSync } from "node:child_process";
import { mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import {
  arrange,
  ask,
  chrome,
  goto,
  launch,
  openFiles,
  out,
  panel,
  park,
  playTo,
  seek,
  split,
  testid,
} from "./app.mjs";

const [argo, rover, roverLater, ...only] = process.argv.slice(2);
if (!argo || !rover || !roverLater) {
  console.error(
    "usage: shots.mjs <argo.mcap> <rover.mcap> <later rover.mcap> [shot…]",
  );
  process.exit(2);
}
/** Where `rover.py serve` listens. */
const BRIDGE = process.env.ROVER_BRIDGE ?? "ws://localhost:8765";
/** Where `disrupt-platform serve` listens, with the recordings uploaded to it. */
const PLATFORM = process.env.PLATFORM ?? "http://127.0.0.1:4890";

/** A Foxglove layout for the rover, with an extension's panel the app does not have. */
const LAYOUT = new URL("./rover-layout.json", import.meta.url).pathname;
/** A user script, as Foxglove's are written: the slip between the two wheels. */
const SLIP = `import { Input } from "./types";

type WheelSpeeds = { left: number; right: number };

export const inputs = ["/wheels/speed"];
export const output = "/studio_script/wheel_slip";

// How much faster the right wheel turns than the left, in m/s.
export default function script(event: Input<"/wheels/speed">): { slip: number } {
  const { left, right } = event.message as unknown as WheelSpeeds;
  return { slip: right - left };
}
`;

/** Cut `rect` (CSS pixels, square) from the page into `public/app/<name>.webp`. */
async function cut(page, name, rect) {
  const png = join(out, `${name}.png`);
  await page.screenshot({ path: png, clip: rect });
  execFileSync("ffmpeg", [
    "-y",
    "-loglevel",
    "error",
    "-i",
    png,
    "-vf",
    "scale=1120:1120:flags=lanczos",
    "-quality",
    "90",
    join(out, `${name}.webp`),
  ]);
  rmSync(png);
  console.log(`${name}.webp`);
}

/** A square of `size` from `locator`'s top left, moved by `dx`, `dy`. */
async function from(locator, { size = 560, dx = 0, dy = 0 } = {}) {
  const box = await locator.boundingBox();
  if (!box) throw new Error("not on screen");
  return { x: box.x + dx, y: box.y + dy, width: size, height: size };
}

const panelOf = (page, id) =>
  page.locator(`[data-testid="dashboard-panel"][data-panel-id="${id}"]`);
/** A panel with the bar of tabs above it, which holds its title. */
const withTitle = async (page, id, size = 640) =>
  from(panelOf(page, id), { size, dy: -32 });

/**
 * One source opened with one dashboard, paused at `at` seconds, the page at `view`
 * (CSS pixels), and given `settle` ms to draw.
 */
async function scene({
  file,
  name,
  layout,
  more,
  at,
  play,
  view,
  timeline = false,
  settle = 2500,
}) {
  await arrange(file, name, layout, more);
  const run = await launch({ view });
  await openFiles(run.page, [file]);
  await testid(run.page, "dashboard-panel").first().waitFor();
  await chrome(run.page, { timeline });
  if (at !== undefined) await seek(run.page, at);
  if (play !== undefined) await playTo(run.page, play);
  await run.page.waitForTimeout(settle);
  await park(run.page);
  return run;
}

/** The app connected to the live rover, the list of topics left out. */
async function connectBridge(page, kind) {
  await goto(page);
  await testid(page, `source-kind-${kind}`).click();
  await testid(page, "bridge-address").fill(BRIDGE);
  await testid(page, "bridge-connect").click();
  await page
    .locator('[data-testid="live"][data-state="connected"]')
    .waitFor({ timeout: 30_000 });
}

/** Where `ms` from the start lies across the timeline's tracks, in page pixels. */
async function xOf(canvas, ms) {
  const box = await canvas.boundingBox();
  const from = Number(await canvas.getAttribute("data-from-ms"));
  const span = Number(await canvas.getAttribute("data-span-ms"));
  return box.x + ((ms - from) / span) * box.width;
}

const VIEW_TIMELINE = { width: 1000, height: 640 };

/** The rover's recording with a plot of its wheels and the timeline out. */
const timelineScene = async (at) => {
  const run = await scene({
    file: rover,
    name: "Wheels",
    layout: panel("plot", "Plot", {
      paths: [
        { value: "/wheels/speed.left", enabled: true, label: "left (m/s)" },
        { value: "/wheels/speed.right", enabled: true, label: "right (m/s)" },
      ],
      showLegend: true,
      legendDisplay: "floating",
    }),
    at,
    timeline: true,
    view: VIEW_TIMELINE,
  });
  return run;
};

/**
 * The square at the sheet's bottom: the timeline and the playback bar under it, from
 * the timeline's left or far enough right to hold `focus` whole.
 */
async function timelineSquare(page, focus, size = 600) {
  const timeline = await testid(page, "timeline").boundingBox();
  const bar = await testid(page, "playback-bar").boundingBox();
  let x = timeline.x;
  if (focus) {
    const box = await focus.boundingBox();
    x = Math.min(box.x - 16, Math.max(x, box.x + box.width + 16 - size));
  }
  return { x, y: bar.y + bar.height - size, width: size, height: size };
}

const ARGO_3D = {
  cameraState: {
    distance: 34,
    perspective: true,
    phi: 52,
    target: [0, 0, 0],
    targetOffset: [0, 0, 0],
    targetOrientation: [0, 0, 0, 1],
    thetaOffset: -30,
    fovy: 45,
    near: 0.5,
    far: 5000,
  },
  followMode: "follow-pose",
  scene: { transforms: { visible: false } },
  topics: {
    "/LIDAR_TOP": { visible: true },
    "/markers/annotations": { visible: true },
    "/markers/car": { visible: true },
    "/semantic_map": { visible: true },
  },
};

const shots = {
  async "panel-3d"() {
    const { browser, page } = await scene({
      file: argo,
      name: "3D",
      layout: panel("3d", "3D", ARGO_3D),
      at: 8,
      view: { width: 900, height: 760 },
    });
    await cut(page, "panel-3d", await withTitle(page, "3d"));
    await browser.close();
  },

  async "panel-image"() {
    const { browser, page } = await scene({
      file: argo,
      name: "Camera",
      layout: panel("image", "Image", {
        imageMode: {
          imageTopic: "/camera/ring_front_left/compressed_image_downsampled",
        },
        smooth: true,
      }),
      at: 9,
      view: { width: 900, height: 760 },
    });
    await cut(page, "panel-image", await withTitle(page, "image"));
    await browser.close();
  },

  async "panel-raw"() {
    const { browser, page } = await scene({
      file: argo,
      name: "Raw",
      layout: panel("raw", "RawMessages", { topicPath: "tf" }),
      at: 8,
      view: { width: 900, height: 760 },
    });
    await cut(page, "panel-raw", await withTitle(page, "raw", 560));
    await browser.close();
  },

  async "panel-plot"() {
    const { browser, page } = await scene({
      file: rover,
      name: "Wheels",
      layout: panel("plot", "Plot", {
        paths: [
          { value: "/wheels/speed.left", enabled: true, label: "left (m/s)" },
          { value: "/wheels/speed.right", enabled: true, label: "right (m/s)" },
        ],
        showLegend: true,
        legendDisplay: "floating",
        showXAxisLabels: true,
        showYAxisLabels: true,
        isSynced: true,
        xAxisVal: "timestamp",
      }),
      play: 38,
      view: { width: 900, height: 760 },
    });
    await cut(page, "panel-plot", await withTitle(page, "plot"));
    await browser.close();
  },

  async "panel-log"() {
    const { browser, page } = await scene({
      file: rover,
      name: "Log",
      layout: panel("log", "RosOut", {
        searchTerms: [],
        minLogLevel: 1,
        topicToRender: "/rosout",
        nameFilter: {},
      }),
      play: 58,
      view: { width: 900, height: 760 },
    });
    await cut(page, "panel-log", await withTitle(page, "log"));
    await browser.close();
  },

  async "panel-map"() {
    const { browser, page } = await scene({
      file: rover,
      name: "Map",
      layout: panel("map", "map", {
        customTileUrl: "",
        disabledTopics: [],
        followTopic: "/gps/fix",
        layer: "map",
        topicColors: {},
        maxNativeZoom: 18,
      }),
      play: 58,
      view: { width: 900, height: 760 },
      settle: 6000,
    });
    await cut(page, "panel-map", await withTitle(page, "map"));
    await browser.close();
  },

  async "panel-more"() {
    const { browser, page } = await scene({
      file: rover,
      name: "Health",
      layout: split(
        "column",
        [
          split("row", [
            panel("gauge", "Gauge", {
              path: "/battery.percentage",
              minValue: 0,
              maxValue: 100,
              colorMap: "red-yellow-green",
              colorMode: "colormap",
              gradient: ["#0000ff", "#ff00ff"],
              reverse: false,
            }),
            panel("indicator", "Indicator", {
              path: "/mode.mode",
              style: "background",
              fallbackColor: "#a0a0a0",
              fallbackLabel: "Unknown",
              rules: [
                {
                  operator: "==",
                  rawValue: "AUTONOMOUS",
                  color: "#68e24a",
                  label: "Autonomous",
                },
                {
                  operator: "==",
                  rawValue: "LIMITED",
                  color: "#f5a623",
                  label: "Limited",
                },
                {
                  operator: "==",
                  rawValue: "REPLANNING",
                  color: "#4a90e2",
                  label: "Replanning",
                },
              ],
            }),
          ]),
          panel("states", "StateTransitions", {
            paths: [{ value: "/mode.mode", label: "mode" }],
            isSynced: true,
          }),
          panel("table", "Table", { topicPath: "/battery" }),
        ],
        [0.4, 0.25, 0.35],
      ),
      play: 34,
      view: { width: 900, height: 860 },
    });
    await cut(
      page,
      "panel-more",
      await from(testid(page, "dashboard-grid"), { size: 700 }),
    );
    await browser.close();
  },

  async "source-bridge"() {
    await arrange(
      BRIDGE,
      "Drive",
      split(
        "column",
        [
          panel("plot", "Plot", {
            paths: [
              {
                value: "/wheels/speed.left",
                enabled: true,
                label: "left (m/s)",
              },
              {
                value: "/wheels/speed.right",
                enabled: true,
                label: "right (m/s)",
              },
            ],
            showLegend: true,
            legendDisplay: "floating",
          }),
          panel("battery", "RawMessages", { topicPath: "/battery" }),
        ],
        [0.6, 0.4],
      ),
    );
    const { browser, page } = await launch({
      view: { width: 1100, height: 760 },
    });
    await connectBridge(page, "foxglove");
    await page.waitForTimeout(6000);
    await park(page);
    await cut(
      page,
      "source-bridge",
      await from(testid(page, "source-bar"), { size: 700, dx: -2, dy: -2 }),
    );
    await browser.close();
  },

  async "source-rosbridge"() {
    const { browser, page } = await launch({
      view: { width: 1100, height: 760 },
    });
    await ask({ type: "source_close" });
    await goto(page);
    await testid(page, "source-kind-rosbridge").click();
    await testid(page, "bridge-address").fill("ws://robot.local:9090");
    await park(page);
    await page.waitForTimeout(500);
    await cut(
      page,
      "source-rosbridge",
      await from(page.getByRole("heading", { name: "Machines" }), {
        size: 680,
        dx: -28,
        dy: -178,
      }),
    );
    await browser.close();
  },

  async "source-files"() {
    const { browser, page } = await launch({
      view: { width: 1100, height: 760 },
    });
    await ask({ type: "source_close" });
    await goto(page);
    await testid(page, "source-kind-files").click();
    await testid(page, "source-paths").fill(
      ["~/runs/rover_2026-12-09-10-14-03.mcap"].join("\n"),
    );
    await park(page);
    await page.waitForTimeout(500);
    await cut(
      page,
      "source-files",
      await from(page.getByRole("heading", { name: "Machines" }), {
        size: 680,
        dx: -28,
        dy: -178,
      }),
    );
    await browser.close();
  },

  async "source-playback"() {
    const { browser, page } = await scene({
      file: argo,
      name: "Camera",
      layout: panel("image", "Image", {
        imageMode: {
          imageTopic: "/camera/ring_front_center/compressed_image_downsampled",
        },
        smooth: true,
      }),
      at: 7,
      view: { width: 1000, height: 720 },
    });
    await testid(page, "playback-speed").click();
    const menu = page.getByRole("listbox");
    await menu.waitFor();
    await page.waitForTimeout(400);
    const bar = await testid(page, "playback-bar").boundingBox();
    const size = 600;
    await cut(page, "source-playback", {
      x: bar.x + bar.width - size,
      y: bar.y + bar.height - size,
      width: size,
      height: size,
    });
    await browser.close();
  },

  async "source-compare"() {
    const { browser, page } = await scene({
      file: rover,
      name: "Two runs",
      layout: panel("plot", "Plot", {
        paths: [
          {
            value: "/wheels/speed.left",
            enabled: true,
            label: "left wheel (m/s)",
          },
        ],
        showLegend: true,
        legendDisplay: "floating",
      }),
      at: 33,
      view: { width: 1000, height: 720 },
    });
    const pill = testid(page, "compare");
    if (await pill.isVisible()) await pill.click();
    else {
      await testid(page, "source-more").click();
      await testid(page, "source-more-compare").click();
    }
    await testid(page, "compare-paths").fill(roverLater);
    await testid(page, "compare-open").click();
    await page.locator('[data-testid="compare"][data-compared="B"]').waitFor();
    await page.waitForTimeout(1000);
    // The plot asks for B's topic again once B is open, as a person nudging it would.
    await seek(page, 34);
    await page.waitForTimeout(3000);
    await park(page);
    await cut(
      page,
      "source-compare",
      await from(testid(page, "source-bar"), { size: 700, dx: -2, dy: -2 }),
    );
    await browser.close();
  },

  async "source-publish"() {
    await arrange(
      BRIDGE,
      "Teleop",
      split("row", [
        panel("publish", "Publish", {
          topicName: "/cmd_vel",
          datatype: "geometry_msgs/msg/Twist",
          buttonText: "Publish",
          buttonTooltip: "",
          advancedView: true,
          value: JSON.stringify(
            { linear: { x: 0.5, y: 0, z: 0 }, angular: { x: 0, y: 0, z: 0.2 } },
            null,
            2,
          ),
        }),
        panel("mode", "RawMessages", { topicPath: "/mode" }),
      ]),
    );
    const { browser, page } = await launch({
      view: { width: 1100, height: 760 },
    });
    await connectBridge(page, "foxglove");
    await page.waitForTimeout(3000);
    await panelOf(page, "publish")
      .getByRole("button", { name: "Publish" })
      .click();
    await page.waitForTimeout(1500);
    await park(page);
    await cut(page, "source-publish", await withTitle(page, "publish", 600));
    await browser.close();
  },

  async "layout-import"() {
    const { browser, page } = await scene({
      file: rover,
      name: "Wheels",
      layout: panel("plot", "Plot", {
        paths: [{ value: "/wheels/speed.left", enabled: true }],
      }),
      at: 40,
      view: { width: 1100, height: 760 },
    });
    await testid(page, "dashboard-switcher").click();
    const chooser = page.waitForEvent("filechooser");
    await testid(page, "dashboard-import").click();
    await (await chooser).setFiles(LAYOUT);
    await testid(page, "layout-imported").waitFor();
    await page.waitForTimeout(5000);
    await park(page);
    await cut(
      page,
      "layout-import",
      await from(testid(page, "source-bar"), { size: 720, dx: -2, dy: -2 }),
    );
    await browser.close();
  },

  async "layout-scripts"() {
    const { browser, page } = await scene({
      file: rover,
      name: "Slip",
      layout: split(
        "row",
        [
          panel("script", "NodePlayground", { selectedNodeId: "slip" }),
          panel("plot", "Plot", {
            paths: [
              {
                value: "/studio_script/wheel_slip.slip",
                enabled: true,
                label: "slip (m/s)",
              },
            ],
            showLegend: true,
            legendDisplay: "floating",
          }),
        ],
        [0.58, 0.42],
      ),
      more: { userNodes: { slip: { name: "Wheel slip", sourceCode: SLIP } } },
      play: 38,
      view: { width: 1100, height: 760 },
      settle: 4000,
    });
    await cut(page, "layout-scripts", await withTitle(page, "script", 640));
    await browser.close();
  },

  async "layout-variables"() {
    const { browser, page } = await scene({
      file: rover,
      name: "Cells",
      layout: split(
        "column",
        [
          panel("slider", "GlobalVariableSliderPanel", {
            sliderProps: { min: 0, max: 5, step: 1 },
            globalVariableName: "cell",
          }),
          panel("plot", "Plot", {
            paths: [{ value: "/battery.cells[$cell]", enabled: true }],
            showLegend: true,
            legendDisplay: "floating",
          }),
        ],
        [0.24, 0.76],
      ),
      more: { globalVariables: { cell: 3 } },
      play: 42,
      view: { width: 900, height: 760 },
    });
    await cut(page, "layout-variables", await withTitle(page, "slider", 600));
    await browser.close();
  },

  async "layout-paths"() {
    const { browser, page } = await scene({
      file: rover,
      name: "Battery",
      layout: panel("plot", "Plot", {
        paths: [{ value: "/battery.voltage", enabled: true }],
      }),
      at: 40,
      view: { width: 1000, height: 760 },
    });
    await panelOf(page, "plot").hover();
    await testid(page, "panel-settings-open").first().click();
    const field = page.locator('input[value="/battery.voltage"]').first();
    await field.click();
    await field.fill("/battery.");
    await testid(page, "path-suggestion").first().waitFor();
    await page.waitForTimeout(500);
    const box = await page.locator("input:focus").boundingBox();
    await cut(page, "layout-paths", {
      x: Math.max(0, box.x - 40),
      y: Math.max(0, box.y - 120),
      width: 600,
      height: 600,
    });
    await browser.close();
  },

  async "layout-tabs"() {
    const plot = (id, path) =>
      panel(id, "Plot", { paths: [{ value: path, enabled: true }] });
    const { browser, page } = await scene({
      file: rover,
      name: "Rover",
      layout: {
        kind: "tabs",
        panels: [
          {
            kind: "tab",
            id: "tabs",
            active: 0,
            tabs: [
              {
                title: "Drive",
                layout: split("column", [
                  plot("left", "/wheels/speed.left"),
                  plot("right", "/wheels/speed.right"),
                ]),
              },
              { title: "Power", layout: plot("volts", "/battery.voltage") },
              {
                title: "Log",
                layout: panel("log", "RosOut", {
                  topicToRender: "/rosout",
                  minLogLevel: 1,
                }),
              },
            ],
          },
        ],
        active: 0,
      },
      play: 40,
      view: { width: 900, height: 760 },
    });
    await cut(
      page,
      "layout-tabs",
      await from(testid(page, "dashboard-grid"), { size: 640 }),
    );
    await browser.close();
  },

  async "yours-agents"() {
    const { browser, page } = await launch({
      view: { width: 720, height: 760 },
    });
    await goto(page, "#/agents");
    const heading = page.getByRole("heading", { name: "Agents", exact: true });
    await heading.waitFor();
    await page.waitForTimeout(1500);
    await park(page);
    // From the heading to the rules, and no further: what follows is this computer's
    // own plan and its usage, which is no one else's business.
    const top = await heading.boundingBox();
    const usage = await page
      .getByRole("heading", { name: "Usage left" })
      .boundingBox();
    const size = Math.min(640, usage.y - 12 - (top.y - 40));
    await cut(page, "yours-agents", {
      x: top.x - 16,
      y: top.y - 40,
      width: size,
      height: size,
    });
    await browser.close();
  },

  async "yours-assistant"() {
    const { browser, page } = await scene({
      file: argo,
      name: "Drive",
      layout: panel("3d", "3D", ARGO_3D),
      at: 8,
      view: { width: 1200, height: 760 },
    });
    await page.getByRole("button", { name: "Assistant" }).first().click();
    await page.waitForTimeout(3000);
    await park(page);
    await cut(page, "yours-assistant", {
      x: 1200 - 640,
      y: 0,
      width: 640,
      height: 640,
    });
    await browser.close();
  },

  async "yours-platform"() {
    const { browser, page } = await launch({
      view: { width: 1100, height: 760 },
    });
    await ask({ type: "source_close" });
    await goto(page);
    await testid(page, "source-kind-files").click();
    await testid(page, "recording-from-server").click();
    await testid(page, "server-address").fill(PLATFORM);
    const list = page.getByRole("button", { name: "List", exact: true });
    if (await list.count()) await list.click();
    await testid(page, "server-row").first().waitFor();
    await page.waitForTimeout(1000);
    await park(page);
    await cut(
      page,
      "yours-platform",
      await from(page.getByRole("heading", { name: "Machines" }), {
        size: 660,
        dx: -28,
        dy: -40,
      }),
    );
    await browser.close();
  },

  async "timeline-tracks"() {
    const { browser, page } = await timelineScene(33);
    await cut(page, "timeline-tracks", await timelineSquare(page));
    await browser.close();
  },

  async "timeline-gaps"() {
    const { browser, page } = await timelineScene(33);
    // Zoomed in on the GNSS fix lost at 14.2 s, with the wheel and Ctrl, as a pinch.
    const canvas = testid(page, "timeline-canvas");
    const box = await canvas.boundingBox();
    await page.mouse.move(await xOf(canvas, 16_000), box.y + box.height / 2);
    await page.keyboard.down("Control");
    for (let i = 0; i < 4; i++) {
      await page.mouse.wheel(0, -60);
      await page.waitForTimeout(80);
    }
    await page.keyboard.up("Control");
    await page.waitForTimeout(1500);
    await park(page);
    await cut(page, "timeline-gaps", await timelineSquare(page));
    await browser.close();
  },

  async "timeline-events"() {
    const { browser, page } = await timelineScene(33);
    await testid(page, "timeline-events").click();
    await testid(page, "timeline-event")
      .filter({ hasText: "overcurrent" })
      .click();
    await testid(page, "timeline-event-card").waitFor();
    await page.waitForTimeout(800);
    await page.mouse.move(VIEW_TIMELINE.width - 2, 4);
    await cut(
      page,
      "timeline-events",
      await timelineSquare(page, testid(page, "timeline-event-card")),
    );
    await browser.close();
  },

  async "timeline-export"() {
    const { browser, page } = await timelineScene(33);
    const canvas = testid(page, "timeline-canvas");
    const box = await canvas.boundingBox();
    const y = box.y + box.height / 2;
    await page.mouse.move(await xOf(canvas, 12_000), y);
    await page.keyboard.down("Shift");
    await page.mouse.down();
    await page.mouse.move(await xOf(canvas, 38_000), y, { steps: 8 });
    await page.mouse.up();
    await page.keyboard.up("Shift");
    await testid(page, "playback-range-menu").click();
    await testid(page, "playback-range-export").click();
    await testid(page, "export-popup").waitFor();
    await page.waitForTimeout(600);
    await page.mouse.move(VIEW_TIMELINE.width - 2, 4);
    await cut(
      page,
      "timeline-export",
      await timelineSquare(page, testid(page, "export-popup")),
    );
    await browser.close();
  },

  async "timeline-film"() {
    const { browser, page } = await scene({
      file: argo,
      name: "Camera",
      layout: panel("image", "Image", {
        imageMode: {
          imageTopic: "/camera/ring_front_left/compressed_image_downsampled",
        },
      }),
      at: 6,
      timeline: true,
      view: { width: 1100, height: 900 },
      settle: 5000,
    });
    await cut(
      page,
      "timeline-film",
      await from(testid(page, "timeline"), { size: 700, dx: 260 }),
    );
    await browser.close();
  },
};

mkdirSync(out, { recursive: true });
for (const [name, shot] of Object.entries(shots)) {
  if (only.length && !only.includes(name)) continue;
  await shot();
}
