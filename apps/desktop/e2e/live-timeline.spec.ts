import { execFileSync, spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { SERIES_COLORS } from "../src/lib/workbench/palette";
import {
  addPanel,
  BridgeProxy,
  connectBridge,
  needsRos,
  openCompare,
  openRecording,
} from "./live-helpers";

/**
 * The timeline, through the engine of `playwright.live.config.ts`: on a recording made
 * fresh for the run by `e2e/fixtures/make_timeline_recording.py` (twenty seconds; a
 * `/steady` topic at 100 Hz with a dropout made on purpose from 7.250 s to 9.750 s,
 * `/slow` at 2 Hz, thirty `/lane/<n>` topics at 10 Hz, a `/rosout` with an error at
 * 12.500 s, a camera of PNGs changing colour every five seconds and real H.264), and
 * on foxglove_bridge.
 * Each test opens a copy of its own.
 */

const MOD = process.platform === "darwin" ? "Meta" : "Control";

function recording(name: string): string {
  process.env.DISRUPT_E2E_TIMELINE_RECORDING ??= mkdtempSync(
    path.join(tmpdir(), "disrupt-e2e-timeline-"),
  );
  const folder = process.env.DISRUPT_E2E_TIMELINE_RECORDING;
  const made = path.join(folder, "timeline.mcap");
  if (!existsSync(made)) {
    execFileSync(
      "uv",
      [
        "run",
        "--with",
        "mcap==1.6.0",
        "python",
        "-I",
        path.join(__dirname, "fixtures", "make_timeline_recording.py"),
        made,
      ],
      { stdio: "inherit" },
    );
  }
  const copy = path.join(folder, `${name}.mcap`);
  if (!existsSync(copy)) copyFileSync(made, copy);
  return copy;
}

/** Opens a recording and its timeline, and waits for its tracks' first counts. */
async function openTimeline(page: Page, name: string): Promise<Locator> {
  await openRecording(page, recording(name));
  const toggle = page.getByTestId("timeline-toggle");
  if ((await toggle.getAttribute("aria-expanded")) !== "true")
    await toggle.click();
  const canvas = page.getByTestId("timeline-canvas");
  await expect(canvas).toHaveAttribute("data-answers", /^[1-9]/, {
    timeout: 10_000,
  });
  return canvas;
}

/** What the tracks show, in ms from the recording's start. */
async function shown(canvas: Locator) {
  const [from, span] = await Promise.all([
    canvas.getAttribute("data-from-ms"),
    canvas.getAttribute("data-span-ms"),
  ]);
  return { fromMs: Number(from), spanMs: Number(span) };
}

/** Where the time `ms` is across the tracks, in page pixels. */
async function xOf(canvas: Locator, ms: number): Promise<number> {
  const box = await canvas.boundingBox();
  if (!box) throw new Error("the tracks are not on screen");
  const { fromMs, spanMs } = await shown(canvas);
  return box.x + ((ms - fromMs) / spanMs) * box.width;
}

/** The time at page pixel `x` across the tracks, in ms from the start. */
async function msAt(canvas: Locator, x: number): Promise<number> {
  const box = await canvas.boundingBox();
  if (!box) throw new Error("the tracks are not on screen");
  const { fromMs, spanMs } = await shown(canvas);
  return fromMs + ((x - box.x) / box.width) * spanMs;
}

/** The playback time the bar shows, in ms. */
async function playbackMs(page: Page): Promise<number> {
  return Number(await page.getByTestId("playback-time").textContent()) * 1000;
}

/**
 * Steps the playhead to `ms` with the arrow keys, `step` ms a press (Alt for 500),
 * waiting for each step to land: a press made while the last seek is still out steps from
 * where the bar last heard it was, so pressing faster than the engine answers, as on a
 * busy computer, would lose steps.
 */
async function stepTo(page: Page, ms: number, step: 100 | 500 = 100) {
  for (;;) {
    const at = Math.round(await playbackMs(page));
    if (at >= ms) return;
    await page.keyboard.press(step === 500 ? "Alt+ArrowRight" : "ArrowRight");
    await expect
      .poll(async () => Math.round(await playbackMs(page)))
      .toBe(Math.min(ms, at + step));
  }
}

async function pause(page: Page) {
  const play = page.getByTestId("play");
  if ((await play.getAttribute("aria-label")) === "Pause") await play.click();
  await expect(page.getByTestId("playback-bar")).toHaveAttribute(
    "data-playing",
    "false",
  );
}

test("the timeline shows a track for every topic, with its schema and exact count", async ({
  page,
}) => {
  await openTimeline(page, "rows");

  await expect(page.getByTestId("timeline")).toContainText("35 topics");
  const first = page.getByTestId("timeline-row").first();
  await expect(first).toHaveAttribute("data-topic", "/lane/0");
  await expect(first).toContainText("demo.Lane");
  await expect(first).toContainText("201");
  // The rows scroll; the last is the dropout's.
  await page
    .getByTestId("timeline-names")
    .evaluate((names) => names.scrollTo(0, names.scrollHeight));
  const steady = page.locator(
    '[data-testid="timeline-row"][data-topic="/steady"]',
  );
  await expect(steady).toContainText("demo.Steady");
  await expect(steady).toContainText("1,752");
  await expect(steady).toHaveAttribute("data-count", "1752");
  await page.screenshot({ path: "test-results/timeline-recording.png" });
});

test("a dropout made on purpose shows as a gap in the right place, to the millisecond", async ({
  page,
}) => {
  await openTimeline(page, "dropout");
  await page
    .getByTestId("timeline-names")
    .evaluate((names) => names.scrollTo(0, names.scrollHeight));

  await expect(
    page.locator('[data-testid="timeline-row"][data-topic="/steady"]'),
  ).toHaveAttribute("data-gaps", "7250.000-9750.000", { timeout: 10_000 });
  await expect(
    page.locator('[data-testid="timeline-row"][data-topic="/slow"]'),
  ).toHaveAttribute("data-gaps", "");
});

test("pressing on the tracks moves the playhead there, and dragging scrubs", async ({
  page,
}) => {
  const canvas = await openTimeline(page, "seek");
  await pause(page);
  const box = await canvas.boundingBox();
  if (!box) throw new Error("the tracks are not on screen");
  const y = box.y + 80;

  const at = Math.round(await xOf(canvas, 5_000));
  await page.mouse.click(at, y);
  const asked = await msAt(canvas, at);
  await expect
    .poll(async () => Math.abs((await playbackMs(page)) - asked))
    .toBeLessThanOrEqual(1);

  const to = Math.round(await xOf(canvas, 15_000));
  await page.mouse.move(at, y);
  await page.mouse.down();
  for (let x = at; x <= to; x += 40) await page.mouse.move(x, y);
  await page.mouse.move(to, y);
  await page.mouse.up();
  const dragged = await msAt(canvas, to);
  await expect
    .poll(async () => Math.abs((await playbackMs(page)) - dragged))
    .toBeLessThanOrEqual(1);
});

test("zooming keeps the playhead where it is, and the playback bar shows the stretch shown", async ({
  page,
}) => {
  const canvas = await openTimeline(page, "zoom");
  await pause(page);
  await canvas.focus();
  await page.keyboard.press("Home");
  await stepTo(page, 8_000, 500);
  await expect.poll(() => playbackMs(page)).toBe(8_000);
  const whole = await shown(canvas);
  const box = await canvas.boundingBox();
  if (!box) throw new Error("the tracks are not on screen");
  const before = await xOf(canvas, 8_000);
  await expect(page.getByTestId("playback-shown")).toBeHidden();

  await page.keyboard.press("=");
  await expect
    .poll(async () => (await shown(canvas)).spanMs)
    .toBeCloseTo(whole.spanMs / 2, 3);
  expect(Math.abs((await xOf(canvas, 8_000)) - before)).toBeLessThan(1);
  await expect(page.getByTestId("playback-shown")).toBeVisible();

  // Zoomed with Cmd and the wheel, around the pointer. On a whole pixel, since WebKit
  // hands the page whole pixels and a fraction of one is milliseconds once zoomed.
  const pointer = Math.round(box.x + box.width * 0.25);
  const under = await msAt(canvas, pointer);
  await page.mouse.move(pointer, box.y + 80);
  await page.keyboard.down(MOD);
  await page.mouse.wheel(0, -200);
  await page.keyboard.up(MOD);
  await expect
    .poll(async () => (await shown(canvas)).spanMs)
    .toBeLessThan(whole.spanMs / 2);
  expect(Math.abs((await msAt(canvas, pointer)) - under)).toBeLessThan(1);
  await page.screenshot({ path: "test-results/timeline-zoomed.png" });

  // A sideways swipe pans.
  const panned = await shown(canvas);
  await page.mouse.wheel(120, 0);
  await expect
    .poll(async () => (await shown(canvas)).fromMs)
    .toBeGreaterThan(panned.fromMs);

  await canvas.focus();
  await page.keyboard.press("0");
  await expect
    .poll(async () => (await shown(canvas)).spanMs)
    .toBeCloseTo(whole.spanMs, 3);
  await expect(page.getByTestId("playback-shown")).toBeHidden();
});

/** The row of `topic` on the timeline. */
function row(page: Page, topic: string): Locator {
  return page.locator(`[data-testid="timeline-row"][data-topic="${topic}"]`);
}

test("a track is selected by its name and the arrows, and its menu pins, hides and opens it", async ({
  page,
}) => {
  await openTimeline(page, "rows-menu");
  const names = page.getByTestId("timeline-names");

  await row(page, "/lane/1").click();
  await expect(row(page, "/lane/1")).toHaveAttribute("aria-selected", "true");
  await expect(names).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(row(page, "/lane/10")).toHaveAttribute("aria-selected", "true");
  await expect(row(page, "/lane/1")).toHaveAttribute("aria-selected", "false");
  await page.screenshot({ path: "test-results/timeline-selected.png" });

  // Enter opens what can be done with it; pinned, it goes to the top.
  await page.keyboard.press("Enter");
  const menu = page.getByTestId("timeline-menu");
  await expect(menu).toBeVisible();
  await expect(page.getByTestId("timeline-row-open")).toHaveText(
    "Open in Raw Messages",
  );
  await page.screenshot({ path: "test-results/timeline-row-menu.png" });
  await page.getByTestId("timeline-row-pin").click();
  await expect(page.getByTestId("timeline-row").first()).toHaveAttribute(
    "data-topic",
    "/lane/10",
  );
  await expect(row(page, "/lane/10")).toHaveAttribute("data-pinned", "true");

  // Hidden, it leaves the list, and the header offers it back.
  await row(page, "/lane/0").click({ button: "right" });
  // The menu of the track pinned may still be leaving the page.
  await page
    .getByRole("menu", { name: "What to do with /lane/0" })
    .getByTestId("timeline-row-hide")
    .click();
  await expect(row(page, "/lane/0")).toHaveCount(0);
  const hidden = page.getByTestId("timeline-show-hidden");
  await expect(hidden).toHaveText("1 hidden");

  // Kept for this recording, opened again.
  await page.reload();
  await openTimeline(page, "rows-menu");
  await expect(page.getByTestId("timeline-row").first()).toHaveAttribute(
    "data-topic",
    "/lane/10",
  );
  await expect(row(page, "/lane/0")).toHaveCount(0);
  await page.getByTestId("timeline-show-hidden").click();
  await expect(row(page, "/lane/0")).toHaveCount(1);
  await expect(page.getByTestId("timeline-show-hidden")).toHaveCount(0);

  // Opened in the panel its schema suits, showing it: the row out of view is reached
  // by the keyboard, which scrolls it in.
  await names.focus();
  await page.keyboard.press("End");
  await expect(row(page, "/video/h264")).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowUp");
  await expect(row(page, "/steady")).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("ArrowUp");
  await expect(row(page, "/slow")).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Enter");
  await page.getByTestId("timeline-row-open").click();
  const raw = page.getByTestId("raw-messages");
  await expect(raw).toHaveCount(1);
  await expect(raw).toContainText("at_ms");
});

test("a log is drawn as ticks in its levels' colours, and the pointer shows what it said", async ({
  page,
}) => {
  const canvas = await openTimeline(page, "log");
  await pause(page);
  const rosout = row(page, "/rosout");
  await page.getByTestId("timeline-names").focus();
  await page.keyboard.press("End");
  await expect(rosout).toHaveAttribute("data-drawn", "logs", {
    timeout: 10_000,
  });
  await expect(rosout).toHaveAttribute("data-count", "24");

  const rowBox = await rosout.boundingBox();
  if (!rowBox) throw new Error("the log's row is not on screen");
  const y = rowBox.y + rowBox.height / 2;
  await page.mouse.move(await xOf(canvas, 12_500), y);
  const card = page.getByTestId("timeline-said");
  await expect(card).toBeVisible();
  await expect(card).toHaveAttribute("data-level", "4");
  await expect(card).toContainText("Error");
  await expect(card).toContainText("/arm");
  await expect(card).toContainText("joint 3 over its limit");
  await expect(card).toContainText("12.500");
  await page.screenshot({ path: "test-results/timeline-log.png" });

  // The warning, and nothing where nothing was said.
  await page.mouse.move(await xOf(canvas, 5_001), y);
  await expect(card).toHaveAttribute("data-level", "3");
  await expect(card).toContainText("late frame");
  await page.mouse.move(await xOf(canvas, 8_500), y);
  await expect(card).toHaveCount(0);
  // Off the log's row, nothing either.
  await page.mouse.move(await xOf(canvas, 12_500), y - rowBox.height);
  await expect(card).toHaveCount(0);
});

/**
 * How many pixels of `box` on screen are close to `hex`, per pixel of its width: about 1
 * for a line across it, more for a band.
 */
async function colourShare(
  page: Page,
  box: { x: number; y: number; width: number; height: number },
  hex: string,
): Promise<number> {
  const png = await page.screenshot({ clip: box });
  return page.evaluate(
    async ({ base64, hex }) => {
      const image = new Image();
      image.src = `data:image/png;base64,${base64}`;
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = image.width;
      canvas.height = image.height;
      const context = canvas.getContext("2d");
      if (!context) throw new Error("no 2D context");
      context.drawImage(image, 0, 0);
      const wanted = [1, 3, 5].map((at) =>
        Number.parseInt(hex.slice(at, at + 2), 16),
      );
      const { data } = context.getImageData(0, 0, image.width, image.height);
      let close = 0;
      for (let i = 0; i < data.length; i += 4) {
        const distance =
          Math.abs(data[i] - wanted[0]) +
          Math.abs(data[i + 1] - wanted[1]) +
          Math.abs(data[i + 2] - wanted[2]);
        if (distance < 48) close++;
      }
      return close / image.width;
    },
    { base64: png.toString("base64"), hex },
  );
}

/** The part of the tracks beside `topic`'s row, on screen. */
async function trackBox(page: Page, topic: string) {
  const canvas = await page.getByTestId("timeline-canvas").boundingBox();
  const named = await row(page, topic).boundingBox();
  if (!canvas || !named) throw new Error(`${topic}'s track is not on screen`);
  return { x: canvas.x, y: named.y, width: canvas.width, height: named.height };
}

test("a value's envelope is drawn along its track, chosen from its menu or as a Plot draws it", async ({
  page,
}) => {
  await openTimeline(page, "envelope");
  const lane = row(page, "/lane/1");
  const colour = SERIES_COLORS[0];
  // Nothing in that colour yet but the playhead, whose indigo is close to it.
  expect(
    await colourShare(page, await trackBox(page, "/lane/1"), colour),
  ).toBeLessThan(0.3);

  // Chosen from its menu, through the one field paths are typed in.
  await lane.click({ button: "right" });
  await page.getByTestId("timeline-row-value").click();
  const field = page.getByTestId("timeline-value-path");
  await expect(field).toBeFocused();
  await expect(field).toHaveValue("/lane/1.");
  // Opening it moved nothing on the page.
  expect(await page.evaluate(() => document.documentElement.scrollLeft)).toBe(
    0,
  );
  await field.fill("/lane/1.at_ms");
  await field.press("Enter");
  await expect(page.getByTestId("timeline-value")).toHaveCount(0);
  await expect(lane).toHaveAttribute("data-drawn", "envelope", {
    timeout: 15_000,
  });
  await expect(lane.getByTestId("timeline-row-value-path")).toHaveText(
    ".at_ms",
  );
  // Drawn right across the track, in the first series colour.
  await expect
    .poll(async () =>
      colourShare(page, await trackBox(page, "/lane/1"), colour),
    )
    .toBeGreaterThan(0.9);
  await page.screenshot({ path: "test-results/timeline-envelope.png" });

  // A path a Plot draws shows on its topic's track without being chosen.
  await addPanel(page, "Plot");
  const start = page.getByTestId("path-start").getByTestId("path-field");
  await start.fill("/lane/0.at_ms");
  await start.press("Enter");
  await expect(row(page, "/lane/0")).toHaveAttribute("data-drawn", "envelope", {
    timeout: 15_000,
  });

  // Put away from the same menu.
  await lane.click({ button: "right" });
  await page.getByTestId("timeline-row-no-value").click();
  await expect(lane).toHaveAttribute("data-drawn", "messages");
  await expect(lane.getByTestId("timeline-row-value-path")).toHaveCount(0);
});

test("a camera's pictures and a video's keyframes are drawn along their tracks", async ({
  page,
}) => {
  const canvas = await openTimeline(page, "film");
  await pause(page);
  await page.getByTestId("timeline-names").focus();
  await page.keyboard.press("End");
  const camera = row(page, "/video/camera");
  await expect(camera).toHaveAttribute("data-film", /^[1-9]/, {
    timeout: 15_000,
  });

  // Each picture where it was taken: red in the first five seconds, blue from ten.
  const track = await trackBox(page, "/video/camera");
  const around = async (ms: number) => ({
    ...track,
    x: (await xOf(canvas, ms)) - 15,
    width: 30,
  });
  await expect
    .poll(async () => colourShare(page, await around(2_000), "#ef4444"))
    .toBeGreaterThan(10);
  await expect
    .poll(async () => colourShare(page, await around(12_000), "#3b82f6"))
    .toBeGreaterThan(10);
  expect(await colourShare(page, await around(2_000), "#3b82f6")).toBe(0);

  // The video's keyframes, decoded by WebCodecs as the Image panel's are.
  await expect(row(page, "/video/h264")).toHaveAttribute(
    "data-film",
    /^[1-9]/,
    {
      timeout: 15_000,
    },
  );
  // Zoomed in on its second, the test pattern's colours fill its track.
  const video = await trackBox(page, "/video/h264");
  await page.mouse.move(await xOf(canvas, 2_500), video.y + video.height / 2);
  await page.keyboard.down(MOD);
  for (let i = 0; i < 6; i++) await page.mouse.wheel(0, -300);
  await page.keyboard.up(MOD);
  await expect
    .poll(async () => (await shown(canvas)).spanMs)
    .toBeLessThan(4_000);
  await expect
    .poll(async () => saturatedShare(page, await trackBox(page, "/video/h264")))
    .toBeGreaterThan(5);
  await page.screenshot({ path: "test-results/timeline-film.png" });
});

/** How many strongly coloured pixels of `box` there are, per pixel of its width. */
async function saturatedShare(
  page: Page,
  box: { x: number; y: number; width: number; height: number },
): Promise<number> {
  const png = await page.screenshot({ clip: box });
  return page.evaluate(async (base64) => {
    const image = new Image();
    image.src = `data:image/png;base64,${base64}`;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = image.width;
    canvas.height = image.height;
    const context = canvas.getContext("2d");
    if (!context) throw new Error("no 2D context");
    context.drawImage(image, 0, 0);
    const { data } = context.getImageData(0, 0, image.width, image.height);
    let strong = 0;
    for (let i = 0; i < data.length; i += 4) {
      const top = Math.max(data[i], data[i + 1], data[i + 2]);
      const bottom = Math.min(data[i], data[i + 1], data[i + 2]);
      if (top - bottom > 80) strong++;
    }
    return strong / image.width;
  }, png.toString("base64"));
}

test("the timeline is summoned and put away with Cmd J, and keeps its height", async ({
  page,
}) => {
  await openRecording(page, recording("summoned"));
  const timeline = page.getByTestId("timeline");
  const toggle = page.getByTestId("timeline-toggle");
  if ((await toggle.getAttribute("aria-expanded")) === "true")
    await toggle.click();
  await expect(timeline).toHaveCount(0);

  await page.keyboard.press(`${MOD}+j`);
  await expect(timeline).toBeVisible();
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  const height = (await timeline.boundingBox())?.height ?? 0;
  await page.getByTestId("timeline-resize").focus();
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowUp");
  await expect
    .poll(async () => (await timeline.boundingBox())?.height)
    .toBeCloseTo(height + 48, 0);

  await page.keyboard.press(`${MOD}+j`);
  await expect(timeline).toHaveCount(0);
  await page.keyboard.press(`${MOD}+j`);
  await expect
    .poll(async () => (await timeline.boundingBox())?.height)
    .toBeCloseTo(height + 48, 0);
});

test.describe("on a live source", () => {
  needsRos();

  test("a topic taken grows its track live, and pressing back on it says how to return", async ({
    page,
  }) => {
    const proxy = await BridgeProxy.start();
    try {
      await connectBridge(page, proxy.url);
      const toggle = page.getByTestId("timeline-toggle");
      if ((await toggle.getAttribute("aria-expanded")) !== "true")
        await toggle.click();
      await expect(page.getByTestId("timeline-row").first()).toBeVisible({
        timeout: 10_000,
      });
      await expect(page.getByTestId("timeline")).toHaveAttribute(
        "data-source",
        "live",
      );
      // The topic list takes every topic while it is open, for their rates; with it
      // hidden, a topic nothing shows is not taken, so its track stops growing, and
      // keeps what came before.
      await page.keyboard.press(`${MOD}+b`);
      const untaken = page.locator(
        '[data-testid="timeline-row"][data-taken="false"]',
      );
      await expect(untaken.first()).toBeVisible();
      const topic = await untaken.first().getAttribute("data-topic");
      if (!topic) throw new Error("no topic");
      const row = page.locator(
        `[data-testid="timeline-row"][data-topic="${topic}"]`,
      );
      const count = async () => Number(await row.getAttribute("data-count"));
      await page.waitForTimeout(1_500);
      const held = await count();
      await page.waitForTimeout(2_500);
      expect(await count()).toBe(held);

      // Taken again, its track grows.
      await page.keyboard.press(`${MOD}+b`);
      await expect(row).toHaveAttribute("data-taken", "true", {
        timeout: 10_000,
      });
      await expect.poll(count, { timeout: 10_000 }).toBeGreaterThan(held);

      const canvas = page.getByTestId("timeline-canvas");
      const box = await canvas.boundingBox();
      if (!box) throw new Error("the tracks are not on screen");
      await page.mouse.click(box.x + box.width * 0.9, box.y + 60);
      const live = page.getByTestId("timeline-live");
      await expect(live).toBeVisible();
      await page.screenshot({ path: "test-results/timeline-live.png" });
      await live.click();
      await expect(live).toHaveCount(0);
    } finally {
      await proxy.cut();
    }
  });

  test("a live camera taken by a panel draws what arrived along its track", async ({
    page,
  }) => {
    // A camera of the run's own, published in the ROS 2 container: a 2 × 2 picture of
    // one red, ten times a second.
    const camera = `/e2e_film_${Date.now()}/image`;
    const red = "239, 68, 68";
    const picture = `{header: {frame_id: camera}, height: 2, width: 2, encoding: rgb8, step: 6, data: [${Array(4).fill(red).join(", ")}]}`;
    const publisher = spawn(
      "docker",
      [
        "exec",
        "disrupt-ros-jazzy-1",
        "bash",
        "-lc",
        `source /opt/ros/jazzy/setup.bash && timeout 90 ros2 topic pub -r 10 ${camera} sensor_msgs/msg/Image "${picture}"`,
      ],
      { stdio: "ignore" },
    );
    const proxy = await BridgeProxy.start();
    try {
      await connectBridge(page, proxy.url);
      // An Image panel takes the camera, once the bridge offers it; the timeline keeps
      // what arrives.
      await expect(
        page.getByRole("button", { name: new RegExp(`^${camera} `) }),
      ).toBeVisible({ timeout: 20_000 });
      await addPanel(page, "Image");
      const field = page.getByTestId("path-start").getByTestId("path-field");
      await field.fill(camera);
      await field.press("Enter");
      const toggle = page.getByTestId("timeline-toggle");
      if ((await toggle.getAttribute("aria-expanded")) !== "true")
        await toggle.click();
      const track = row(page, camera);
      await track.scrollIntoViewIfNeeded();
      await expect(track).toHaveAttribute("data-taken", "true", {
        timeout: 10_000,
      });
      await expect(track).toHaveAttribute("data-film", /^[1-9]/, {
        timeout: 15_000,
      });
      // Its pictures fill its track where they arrived: the newest seconds, at the right
      // of the minute shown.
      const box = await trackBox(page, camera);
      const newest = {
        ...box,
        x: box.x + box.width * 0.85,
        width: box.width * 0.15,
      };
      await expect
        .poll(async () => colourShare(page, newest, "#ef4444"), {
          timeout: 10_000,
        })
        .toBeGreaterThan(10);
      await page.screenshot({ path: "test-results/timeline-live-film.png" });
      const oldest = { ...box, width: box.width * 0.15 };
      expect(await colourShare(page, oldest, "#ef4444")).toBe(0);
    } finally {
      publisher.kill();
      await proxy.cut();
    }
  });

  test("Shift-dragging on a live source's tracks chooses a range, said above the names, whose menu asks the assistant", async ({
    page,
  }) => {
    const proxy = await BridgeProxy.start();
    try {
      await connectBridge(page, proxy.url);
      const toggle = page.getByTestId("timeline-toggle");
      if ((await toggle.getAttribute("aria-expanded")) !== "true")
        await toggle.click();
      await expect(page.getByTestId("timeline-row").first()).toBeVisible({
        timeout: 10_000,
      });
      const canvas = page.getByTestId("timeline-canvas");
      await expect(canvas).toHaveAttribute("data-answers", /^[1-9]/, {
        timeout: 10_000,
      });
      // Some seconds of the bridge to choose from.
      await page.waitForTimeout(3_000);
      const box = await canvas.boundingBox();
      if (!box) throw new Error("the tracks are not on screen");
      const y = box.y + box.height / 2;
      // A live view is a minute wide, so only its right end has data: from 2.5 s
      // before its end to 0.5 s before.
      const { fromMs, spanMs } = await shown(canvas);
      const at = Math.round(await xOf(canvas, fromMs + spanMs - 2_500));
      const to = Math.round(await xOf(canvas, fromMs + spanMs - 500));
      await page.mouse.move(at, y);
      await page.keyboard.down("Shift");
      await page.mouse.down();
      await page.mouse.move(to, y, { steps: 8 });
      await page.mouse.up();
      await page.keyboard.up("Shift");

      // Drawn on the tracks, and said above the names with its length, the plots left
      // following now.
      const range = page.getByTestId("timeline-range");
      await expect(range).toBeVisible();
      const drawn = await rangeShown(canvas);
      if (!drawn) throw new Error("no range drawn");
      await expect(range.getByTestId("timeline-range-length")).toHaveText(
        ((drawn.toMs - drawn.fromMs) / 1000).toFixed(3),
      );
      await expect(page.getByTestId("timeline-live")).toHaveCount(0);
      // The assistant is offered at once, beside it, without opening the menu, and
      // clear of the range's own buttons in the names' narrow width.
      const ask = page.getByTestId("timeline-ask");
      await expect(ask).toBeVisible();
      await expect(ask).toHaveAccessibleName("Ask the assistant");
      const askBox = await ask.boundingBox();
      const menuBox = await range
        .getByTestId("timeline-range-menu")
        .boundingBox();
      const clearBox = await range
        .getByTestId("timeline-range-clear")
        .boundingBox();
      if (!askBox || !menuBox || !clearBox)
        throw new Error("the range's buttons are not on screen");
      expect(askBox.x).toBeGreaterThanOrEqual(menuBox.x + menuBox.width);
      expect(askBox.x).toBeGreaterThanOrEqual(clearBox.x + clearBox.width);

      // Its menu has no event or export, which need a recording.
      await range.getByTestId("timeline-range-menu").click();
      await expect(
        page.locator('[data-testid^="timeline-range-"][role="menuitem"]'),
      ).toHaveText([
        /Zoom the tracks to it/,
        /Copy its start and end/,
        "Ask the assistant about it",
      ]);
      await page.screenshot({ path: "test-results/timeline-live-range.png" });
      await page.getByTestId("timeline-range-ask").click();
      const assistant = page.getByTestId("assistant");
      await expect(
        assistant
          .getByRole("list", { name: "Slices to ask about" })
          .getByTestId("assistant-slice"),
      ).toContainText("live ROS source");

      // The close button lets it go.
      await range.getByTestId("timeline-range-clear").click();
      await expect(range).toHaveCount(0);
      expect(await rangeShown(canvas)).toBeNull();
    } finally {
      await proxy.cut();
    }
  });
});

test("Shift-dragging on the tracks chooses the range, and the assistant is offered at once and in the range's menu, and is asked about it with what each topic did over it", async ({
  page,
}) => {
  const canvas = await openTimeline(page, "ask");
  await pause(page);
  const before = await playbackMs(page);

  // Shift-dragged from 6 s to 11 s across the tracks, over the dropout of /steady.
  const box = await canvas.boundingBox();
  if (!box) throw new Error("the tracks are not on screen");
  const y = box.y + box.height / 2;
  const at = Math.round(await xOf(canvas, 6_000));
  const to = Math.round(await xOf(canvas, 11_000));
  const fromMs = Math.round(await msAt(canvas, at));
  const toMs = Math.round(await msAt(canvas, to));
  await page.mouse.move(at, y);
  await page.keyboard.down("Shift");
  await page.mouse.down();
  await page.mouse.move(to, y, { steps: 8 });
  await page.mouse.up();
  await page.keyboard.up("Shift");

  // The range, drawn on the tracks and said on the bar to the millisecond; the
  // playhead stays where it was.
  await expect.poll(() => rangeShown(canvas)).toEqual({ fromMs, toMs });
  await expect(page.getByTestId("playback-range-length")).toHaveText(
    ((toMs - fromMs) / 1000).toFixed(3),
  );
  expect(await playbackMs(page)).toBe(before);
  // Both say in words what they are, not a bare ⋮ or icon.
  await expect(page.getByTestId("playback-range-menu")).toHaveText("Actions");
  await expect(page.getByTestId("timeline-ask")).toHaveText(
    "Ask the assistant",
  );

  // Handed over from the range's menu, next to Export, the assistant opens with it,
  // and the question goes with its block.
  await page.getByTestId("playback-range-menu").click();
  const items = page.locator(
    '[data-testid^="playback-range-"][role="menuitem"]',
  );
  await expect(items).toHaveText([
    /Zoom the tracks to it/,
    /Copy its start and end/,
    /Mark it as an event/,
    /Export it to a new file/,
    "Export it as a video",
    "Ask the assistant about it",
  ]);
  // Offered on the tracks too, as soon as the range is chosen: asked from there.
  await page.keyboard.press("Escape");
  await expect(items).toHaveCount(0);
  await page.getByTestId("timeline-ask").click();
  const assistant = page.getByTestId("assistant");
  await expect(assistant).toBeVisible();
  const chip = assistant
    .getByRole("list", { name: "Slices to ask about" })
    .getByTestId("assistant-slice");
  await expect(chip).toContainText("ask.mcap");
  await assistant.getByTestId("assistant-input").fill("Why did /steady stop?");
  await assistant.getByTestId("assistant-input").press("Enter");
  await expect(assistant.getByTestId("assistant-said").last()).toHaveText(
    "Why did /steady stop?",
  );
  await expect(
    assistant
      .getByRole("list", { name: "Slices asked about" })
      .getByTestId("assistant-slice"),
  ).toContainText("ask.mcap");
  // What it was told of /steady: half its 100 Hz over 5 s, and quiet through the dropout.
  await expect(assistant.getByTestId("assistant-answer").last()).toContainText(
    /Told: \/steady \(demo\.Steady\): 2\d\d messages, [\d.]+ Hz, quiet once, 2\.\d{3} s in all/,
  );
  await page.screenshot({ path: "test-results/timeline-range-ask.png" });

  // Escape on the tracks lets the range go.
  await canvas.focus();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("playback-range")).toHaveCount(0);
  await expect(page.getByTestId("timeline-ask")).toHaveCount(0);
  expect(await rangeShown(canvas)).toBeNull();
});

test("the source's bar gives way as it narrows, and nothing in it is drawn over anything else", async ({
  page,
}) => {
  await openTimeline(page, "bar");
  const bar = page.getByTestId("source-bar");
  // The assistant open beside the page takes the bar's room, as it did when the
  // controls were first seen drawn over each other.
  await page.keyboard.press(`${MOD}+I`);
  await expect(page.getByTestId("assistant")).toBeVisible();
  for (const width of [1600, 1440, 1280, 1200, 1160, 1100, 980]) {
    await page.setViewportSize({ width, height: 900 });
    // A side panel decides whether to float once it sees the new width, and the page
    // is laid out again after: three frames covers both.
    await page.evaluate(
      () =>
        new Promise<void>((done) =>
          requestAnimationFrame(() =>
            requestAnimationFrame(() => requestAnimationFrame(() => done())),
          ),
        ),
    );
    // Every control in the bar, and the source's name, where they are drawn.
    const boxes = await bar.evaluate((element) => {
      const bar = element.getBoundingClientRect();
      const shown = [
        ...element.querySelectorAll("button, [data-testid='bridge-state']"),
      ]
        .map((node) => ({
          name: (node as HTMLElement).innerText.trim() || node.ariaLabel || "",
          box: node.getBoundingClientRect(),
        }))
        .filter(({ box }) => box.width > 0 && box.height > 0);
      const name = element.querySelector("[data-testid='bridge-state']");
      return {
        nameWidth: name ? name.getBoundingClientRect().width : 0,
        bar: { left: bar.left, right: bar.right },
        shown: shown.map(({ name, box }) => ({
          name,
          left: box.left,
          right: box.right,
        })),
      };
    });
    // The source's name is cut short, never squeezed away.
    expect(boxes.nameWidth, `the name at ${width} px`).toBeGreaterThanOrEqual(
      60,
    );
    for (const one of boxes.shown) {
      expect(one.left, `${one.name} at ${width} px`).toBeGreaterThanOrEqual(
        boxes.bar.left - 0.5,
      );
      expect(one.right, `${one.name} at ${width} px`).toBeLessThanOrEqual(
        boxes.bar.right + 0.5,
      );
    }
    for (const [i, a] of boxes.shown.entries())
      for (const b of boxes.shown.slice(i + 1)) {
        // Nested elements (a button in the name) are not two things.
        const overlap = Math.min(a.right, b.right) - Math.max(a.left, b.left);
        const nested =
          (a.left <= b.left && a.right >= b.right) ||
          (b.left <= a.left && b.right >= a.right);
        if (!nested)
          expect(
            overlap,
            `${a.name} and ${b.name} at ${width} px`,
          ).toBeLessThanOrEqual(0.5);
      }
  }
  // Narrowest, the assistant floats, under the bar, so it covers none of it.
  await expect(page.locator('[data-panel="assistant"]')).toHaveAttribute(
    "data-floating",
  );
  await page.getByTestId("source-more").click({ trial: true });
  // The words have gone and the names stay for assistive technology.
  await expect(bar.getByRole("button", { name: "Add panel" })).toBeVisible();
  await page.screenshot({ path: "test-results/source-bar-narrow.png" });
});

/** The range the tracks draw, in ms from the start, or null for none. */
async function rangeShown(canvas: Locator) {
  const text = await canvas.getAttribute("data-range");
  if (!text) return null;
  const [from, to] = text.split("-").map(Number);
  return { fromMs: from, toMs: to };
}

/** The range the playback bar writes: its start, end and length. */
async function rangeWords(page: Page) {
  const [from, to, length] = await Promise.all(
    ["from", "to", "length"].map((part) =>
      page.getByTestId(`playback-range-${part}`).textContent(),
    ),
  );
  return { from, to, length };
}

test("dragging along the ruler chooses a range, drawn on the tracks and the bar with its exact ends, and Play plays just that", async ({
  page,
}) => {
  const canvas = await openTimeline(page, "range");
  await pause(page);
  const box = await canvas.boundingBox();
  if (!box) throw new Error("the tracks are not on screen");
  const ruler = box.y + 12;

  // Dragged from about 4 s to about 6 s: each end lands on a whole millisecond.
  const at = Math.round(await xOf(canvas, 4_000));
  const to = Math.round(await xOf(canvas, 6_000));
  const fromMs = Math.round(await msAt(canvas, at));
  const toMs = Math.round(await msAt(canvas, to));
  await page.mouse.move(at, ruler);
  await page.mouse.down();
  for (let x = at; x <= to; x += 30) await page.mouse.move(x, ruler);
  await page.mouse.move(to, ruler);
  await page.mouse.up();

  await expect.poll(() => rangeShown(canvas)).toEqual({ fromMs, toMs });
  await expect(page.getByTestId("playback-range")).toBeVisible();
  await expect
    .poll(() => rangeWords(page))
    .toEqual({
      from: (fromMs / 1000).toFixed(3),
      to: (toMs / 1000).toFixed(3),
      length: ((toMs - fromMs) / 1000).toFixed(3),
    });
  await expect(page.getByTestId("playback-range-band")).toBeVisible();
  // A drag on the ruler chooses; it does not seek.
  expect(Math.round(await playbackMs(page))).toBe(0);
  await page.screenshot({ path: "test-results/timeline-range.png" });

  // Play starts at its start and stops at its end, exactly.
  await page.getByTestId("play").click();
  await expect
    .poll(async () => Math.round(await playbackMs(page)), { timeout: 5_000 })
    .toBeGreaterThanOrEqual(fromMs);
  await expect(page.getByTestId("playback-bar")).toHaveAttribute(
    "data-playing",
    "false",
    { timeout: 10_000 },
  );
  expect(Math.round(await playbackMs(page))).toBe(toMs);

  // Its end is taken and moved on its own.
  const end = Math.round(await xOf(canvas, toMs));
  const later = Math.round(await xOf(canvas, 7_000));
  const laterMs = Math.round(await msAt(canvas, later));
  await page.mouse.move(end, ruler);
  await page.mouse.down();
  for (let x = end; x <= later; x += 30) await page.mouse.move(x, ruler);
  await page.mouse.move(later, ruler);
  await page.mouse.up();
  await expect
    .poll(() => rangeShown(canvas))
    .toEqual({ fromMs, toMs: laterMs });

  // Looping, it plays its stretch over and over.
  await page.getByTestId("playback-loop").click();
  await expect(page.getByTestId("playback-loop")).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await page.getByTestId("play").click();
  await page.waitForTimeout(3_500);
  await expect(page.getByTestId("playback-bar")).toHaveAttribute(
    "data-playing",
    "true",
  );
  const looped = Math.round(await playbackMs(page));
  expect(looped).toBeGreaterThanOrEqual(fromMs);
  expect(looped).toBeLessThanOrEqual(laterMs);
  await pause(page);
});

test("I and O set a range's ends at the playhead; Z zooms to it, Cmd C copies it and Escape lets it go", async ({
  page,
}) => {
  const canvas = await openTimeline(page, "range-keys");
  await pause(page);
  await canvas.focus();
  await page.keyboard.press("Home");
  await stepTo(page, 2_000);
  await expect.poll(() => playbackMs(page)).toBe(2_000);
  await page.keyboard.press("i");
  await stepTo(page, 3_500);
  await expect.poll(() => playbackMs(page)).toBe(3_500);
  await page.keyboard.press("o");

  await expect
    .poll(() => rangeShown(canvas))
    .toEqual({ fromMs: 2_000, toMs: 3_500 });
  await expect
    .poll(() => rangeWords(page))
    .toEqual({ from: "2.000", to: "3.500", length: "1.500" });

  await page.keyboard.press("z");
  await expect
    .poll(async () => (await shown(canvas)).spanMs)
    .toBeCloseTo(1_650, 3);
  expect((await shown(canvas)).fromMs).toBeCloseTo(1_925, 3);
  await page.screenshot({ path: "test-results/timeline-range-zoomed.png" });

  // From the bar too, with the timeline put away: it opens on the range.
  await page.keyboard.press("0");
  await page.keyboard.press(`${MOD}+j`);
  await expect(page.getByTestId("timeline")).toHaveCount(0);
  await page.getByTestId("playback-range-menu").click();
  await page.screenshot({ path: "test-results/timeline-range-menu.png" });
  await page.getByTestId("playback-range-zoom").click();
  await expect(canvas).toBeVisible();
  await expect
    .poll(async () => (await shown(canvas)).spanMs)
    .toBeCloseTo(1_650, 3);
  await canvas.focus();

  await page.evaluate(() => {
    const copied: string[] = [];
    Object.defineProperty(window, "copied", { value: copied });
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText: async (text: string) => copied.push(text) },
    });
  });
  await page.keyboard.press(`${MOD}+c`);
  const copied = await page.evaluate(
    () => (window as unknown as { copied: string[] }).copied,
  );
  expect(copied).toHaveLength(1);
  const [start, end] = copied[0].split(" ");
  expect(start).toMatch(/^\d+\.\d{9}$/);
  const ns = (seconds: string) => BigInt(seconds.replace(".", ""));
  expect(ns(end) - ns(start)).toBe(1_500_000_000n);

  await page.keyboard.press("Escape");
  await expect(page.getByTestId("playback-range")).toHaveCount(0);
  await expect.poll(() => rangeShown(canvas)).toBeNull();
});

/** The events the tracks draw, as `id:start-end` in ms from the start. */
async function eventsShown(canvas: Locator): Promise<string[]> {
  const text = await canvas.getAttribute("data-events");
  return text ? text.split(" ") : [];
}

test("a recording's events show on their row and the bar, and jump to where they are", async ({
  page,
}) => {
  const canvas = await openTimeline(page, "events");
  await pause(page);

  // The two the recording carries in metadata records; the third says no time.
  await expect
    .poll(() => eventsShown(canvas))
    .toEqual([
      "recording:0:3000.000-4500.000",
      "recording:1:7250.000-9750.000",
    ]);
  await expect(page.getByTestId("playback-event")).toHaveCount(2);
  await expect(page.getByTestId("timeline-events")).toHaveAttribute(
    "data-count",
    "2",
  );

  // Listed, and chosen from the list: the playhead to its start, the range its stretch.
  await page.getByTestId("timeline-events").click();
  const items = page.getByTestId("timeline-event");
  await expect(items).toHaveCount(2);
  await expect(items.nth(0)).toContainText("lift");
  await expect(items.nth(0)).toContainText("3.000 s");
  await expect(items.nth(0)).toContainText("1.500 s");
  await page.screenshot({ path: "test-results/timeline-events-list.png" });
  await items.nth(1).click();
  await expect.poll(() => playbackMs(page)).toBe(7_250);
  await expect
    .poll(() => rangeWords(page))
    .toEqual({ from: "7.250", to: "9.750", length: "2.500" });
  const card = page.getByTestId("timeline-event-card");
  await expect(card).toHaveAttribute("data-event", "recording:1");
  await expect(page.getByTestId("timeline-event-times")).toHaveText(
    "7.250–9.750 · 2.500 s",
  );
  await expect(card).toContainText("fault");
  await expect(card).toContainText("not written to");
  await page.keyboard.press("Escape");
  await expect(card).toHaveCount(0);

  // Pressed on its row.
  const box = await canvas.boundingBox();
  if (!box) throw new Error("the tracks are not on screen");
  await page.mouse.click(await xOf(canvas, 3_750), box.y + 28 + 13);
  await expect(card).toHaveAttribute("data-event", "recording:0");
  await expect(card).toContainText("left");
  await page.screenshot({ path: "test-results/timeline-event-card.png" });
  await page.keyboard.press("Escape");
});

test("Cmd E marks an event at the playhead or over the range, kept beside the recording, and its card changes and deletes it", async ({
  page,
}) => {
  const canvas = await openTimeline(page, "events-made");
  await pause(page);
  await canvas.focus();
  await page.keyboard.press("Home");
  await stepTo(page, 12_000, 500);
  await expect.poll(() => playbackMs(page)).toBe(12_000);

  // A moment at the playhead, its card open to type its name.
  await page.keyboard.press(`${MOD}+e`);
  const card = page.getByTestId("timeline-event-card");
  await expect(card).toHaveAttribute("data-event", "kept:1");
  await expect(page.getByTestId("timeline-event-value").first()).toBeFocused();
  await page.keyboard.type("bump");
  await page.keyboard.press("Enter");
  await expect(card).toHaveCount(0);
  await expect
    .poll(() => eventsShown(canvas))
    .toContain("kept:1:12000.000-12000.000");

  // Over the range, from the range's menu, with a property added.
  await canvas.focus();
  await stepTo(page, 14_000, 500);
  await page.keyboard.press("i");
  await stepTo(page, 15_000, 500);
  await page.keyboard.press("o");
  await expect
    .poll(() => rangeWords(page))
    .toEqual({ from: "14.000", to: "15.000", length: "1.000" });
  await page.getByTestId("playback-range-menu").click();
  await page.getByTestId("playback-range-event").click();
  await expect(card).toHaveAttribute("data-event", "kept:2");
  await page.getByTestId("timeline-event-add").click();
  await page.getByTestId("timeline-event-key").last().fill("type");
  await page.getByTestId("timeline-event-value").last().fill("contact");
  await page.screenshot({ path: "test-results/timeline-event-made.png" });
  await page.getByTestId("timeline-event-done").click();
  await expect(card).toHaveCount(0);
  await expect
    .poll(() => eventsShown(canvas))
    .toContain("kept:2:14000.000-15000.000");

  // Kept beside the recording: there after the page is loaded again.
  await page.reload();
  await openTimeline(page, "events-made");
  await expect
    .poll(() => eventsShown(canvas))
    .toEqual([
      "recording:0:3000.000-4500.000",
      "recording:1:7250.000-9750.000",
      "kept:1:12000.000-12000.000",
      "kept:2:14000.000-15000.000",
    ]);
  await page.getByTestId("timeline-events").click();
  await expect(page.getByTestId("timeline-event")).toHaveCount(4);
  await expect(page.getByTestId("timeline-event").nth(2)).toContainText("bump");
  await expect(page.getByTestId("timeline-event").nth(3)).toContainText(
    "contact",
  );

  // Deleted from its card.
  await page.getByTestId("timeline-event").nth(3).click();
  await expect(card).toHaveAttribute("data-event", "kept:2");
  await page.getByTestId("timeline-event-delete").click();
  await expect
    .poll(() => eventsShown(canvas))
    .not.toContain("kept:2:14000.000-15000.000");
  await page.getByTestId("timeline-events").click();
  await page.getByTestId("timeline-event").nth(2).click();
  await expect(card).toHaveAttribute("data-event", "kept:1");
  await page.getByTestId("timeline-event-delete").click();
  await expect.poll(async () => (await eventsShown(canvas)).length).toBe(2);
});

test("an event's type asks for its properties, and its times are typed or dragged, meeting the playhead and other events", async ({
  page,
}) => {
  const canvas = await openTimeline(page, "events-typed");
  await pause(page);

  // A type with a property every event of it must give.
  await page.getByTestId("timeline-event-types").click();
  await page.getByTestId("timeline-event-type-new").click();
  await page.getByTestId("timeline-event-type-name").fill("slip");
  await page.getByTestId("timeline-event-type-add").click();
  await page.getByTestId("timeline-event-type-key").fill("surface");
  await page.getByTestId("timeline-event-type-kind").click();
  await page.getByRole("option", { name: "One of" }).click();
  await page.getByTestId("timeline-event-type-options").fill("tile, carpet");
  await page.getByTestId("timeline-event-type-required").click();
  await page.screenshot({ path: "test-results/timeline-event-type.png" });
  await page.getByTestId("timeline-event-type-save").click();
  await expect(page.getByTestId("timeline-event-types")).toHaveAttribute(
    "data-count",
    "1",
  );
  await page.keyboard.press("Escape");

  // An event of it is not kept until it says its surface.
  await canvas.focus();
  await page.keyboard.press("Home");
  await stepTo(page, 12_000, 500);
  await page.keyboard.press(`${MOD}+e`);
  const card = page.getByTestId("timeline-event-card");
  // Copies of one recording share their events, so its number follows those made
  // before on another copy.
  await expect(card).toHaveAttribute("data-event", /^kept:\d+$/);
  const id = await card.getAttribute("data-event");
  await page.getByTestId("timeline-event-type").click();
  await page.getByRole("option", { name: "slip" }).click();
  const surface = page.locator(
    '[data-testid="timeline-event-field"][data-key="surface"]',
  );
  await expect(surface).toBeVisible();
  await page.getByTestId("timeline-event-done").click();
  await expect(card).toBeVisible();
  await expect(page.getByTestId("timeline-event-field-problem")).toHaveText(
    "`surface` is required by the type `slip`",
  );
  await surface.getByRole("combobox").click();
  await page.getByRole("option", { name: "tile" }).click();
  await expect(page.getByTestId("timeline-event-field-problem")).toHaveCount(0);

  // Its times, linked: an end before the start is refused; the end moves the end, the
  // start the whole event.
  const end = page.getByTestId("timeline-event-end");
  await end.fill("11");
  await end.blur();
  await expect(page.getByTestId("timeline-event-time-problem")).toHaveText(
    "An event cannot end before it starts",
  );
  await end.fill("13.5");
  await end.blur();
  await expect(page.getByTestId("timeline-event-duration")).toHaveValue(
    "1.500",
  );
  const start = page.getByTestId("timeline-event-start");
  await start.fill("12.5");
  await start.blur();
  await expect(end).toHaveValue("14.000");
  await page.screenshot({ path: "test-results/timeline-event-typed.png" });
  // Every field fits the card: nothing pushes it to scroll sideways.
  expect(
    await card.evaluate((c) => c.scrollWidth - c.clientWidth),
  ).toBeLessThanOrEqual(0);
  await page.getByTestId("timeline-event-done").click();
  await expect(card).toHaveCount(0);
  await expect
    .poll(() => eventsShown(canvas))
    .toContain(`${id}:12500.000-14000.000`);

  // Its end dragged near the playhead meets it exactly.
  await canvas.focus();
  await stepTo(page, 16_000, 500);
  const box = await canvas.boundingBox();
  if (!box) throw new Error("the tracks are not on screen");
  const row = box.y + 28 + 13;
  const drag = async (fromX: number, toX: number) => {
    await page.mouse.move(fromX, row);
    await page.mouse.down();
    await page.mouse.move((fromX + toX) / 2, row, { steps: 4 });
    await page.mouse.move(toX, row, { steps: 4 });
    await page.mouse.up();
  };
  await drag((await xOf(canvas, 14_000)) - 2, (await xOf(canvas, 16_000)) + 3);
  await expect
    .poll(() => eventsShown(canvas))
    .toContain(`${id}:12500.000-16000.000`);

  // Moved whole, its start meets the end of the recording's event before it.
  const middle = await xOf(canvas, 14_250);
  await drag(middle, (await xOf(canvas, 14_250 - 2_750)) + 3);
  await expect
    .poll(() => eventsShown(canvas))
    .toContain(`${id}:9750.000-13250.000`);
  await expect(card).toHaveCount(0);

  // Renaming the type takes the event with it; kept after the page is loaded again.
  await page.getByTestId("timeline-event-types").click();
  await page.getByTestId("timeline-event-type-row").first().click();
  await page.getByTestId("timeline-event-type-name").fill("skid");
  await page.getByTestId("timeline-event-type-save").click();
  await expect(page.getByTestId("timeline-event-type-row")).toHaveText([
    /skid/,
  ]);
  await page.keyboard.press("Escape");
  await page.reload();
  await openTimeline(page, "events-typed");
  await expect
    .poll(() => eventsShown(canvas))
    .toContain(`${id}:9750.000-13250.000`);
  await page.getByTestId("timeline-events").click();
  await expect(
    page.locator(`[data-testid="timeline-event"][data-id="${id}"]`),
  ).toContainText("skid");
  await page.keyboard.press("Escape");

  // Deleted, the type leaves its events their properties.
  await page.getByTestId("timeline-event-types").click();
  await page.getByTestId("timeline-event-type-row").first().click();
  await page.getByTestId("timeline-event-type-delete").click();
  await expect(page.getByTestId("timeline-event-types")).toHaveAttribute(
    "data-count",
    "0",
  );
});

/** The offset the Compare pill says, in ms. */
async function offsetMs(page: Page): Promise<number> {
  const text = (await page.getByTestId("compare-offset").textContent()) ?? "";
  const ms = Number(text.replace("−", "-").replace(" s", "")) * 1000;
  return Math.round(ms);
}

test("a second recording opened to compare shows its tracks beside the first's, slides, lines up by an event, and Plot draws a path from both", async ({
  page,
}) => {
  const canvas = await openTimeline(page, "compare-a");
  await pause(page);
  const second = recording("compare-b");

  // Opened from the page's bar, in slot B, starting where the first starts.
  await openCompare(page);
  await page.getByTestId("compare-paths").fill(second);
  await page.screenshot({ path: "test-results/timeline-compare-open.png" });
  await page.getByTestId("compare-open").click();
  await expect(page.getByTestId("compare")).toHaveAttribute(
    "data-compared",
    "B",
  );
  await expect(page.getByTestId("compare-offset")).toHaveText("+0.000 s");
  await expect(page.getByTestId("timeline")).toContainText("70 topics", {
    timeout: 10_000,
  });

  // Interleaved: each of B's tracks under the first's of the same name.
  await page
    .getByTestId("timeline-names")
    .evaluate((names) => names.scrollTo(0, names.scrollHeight));
  await expect(row(page, "//B/steady")).toBeVisible();
  const order = async () => {
    const topics = await page.getByTestId("timeline-row").evaluateAll((all) =>
      all
        .map((r) => ({
          topic: r.getAttribute("data-topic"),
          top: Number.parseFloat((r as HTMLElement).style.top),
        }))
        .sort((a, b) => a.top - b.top)
        .map((r) => r.topic),
    );
    return topics[topics.indexOf("/steady") + 1];
  };
  await expect.poll(order).toBe("//B/steady");
  await expect(row(page, "//B/steady")).toContainText("B");
  await expect(row(page, "//B/steady")).toHaveAttribute(
    "data-gaps",
    "7250.000-9750.000",
    { timeout: 10_000 },
  );
  // Its events come too, in slot B.
  await expect
    .poll(() => eventsShown(canvas))
    .toContain("B/recording:0:3000.000-4500.000");

  // Slid by dragging its tracks: its dropout moves with it.
  const box = await row(page, "//B/steady").boundingBox();
  if (!box) throw new Error("B's row is not on screen");
  const y = box.y + box.height / 2;
  const from = Math.round(await xOf(canvas, 5_000));
  const to = Math.round(await xOf(canvas, 6_500));
  await page.mouse.move(from, y);
  await page.mouse.down();
  for (let x = from; x <= to; x += 25) await page.mouse.move(x, y);
  await page.mouse.move(to, y);
  await page.screenshot({ path: "test-results/timeline-compare-sliding.png" });
  await page.mouse.up();
  await expect.poll(() => offsetMs(page), { timeout: 10_000 }).not.toBe(0);
  const slid = await offsetMs(page);
  expect(Math.abs(slid - 1_500)).toBeLessThan(40);
  await expect(row(page, "//B/steady")).toHaveAttribute(
    "data-gaps",
    `${(7_250 + slid).toFixed(3)}-${(9_750 + slid).toFixed(3)}`,
    { timeout: 10_000 },
  );
  // The first's did not move.
  await expect(row(page, "/steady")).toHaveAttribute(
    "data-gaps",
    "7250.000-9750.000",
  );
  await page.screenshot({ path: "test-results/timeline-compare.png" });

  // Lined up by an event chosen in each: its lift on the first's.
  await openCompare(page);
  await expect(page.getByTestId("compare-event-a")).toContainText("lift");
  await expect(page.getByTestId("compare-event-b")).toContainText("lift");
  await page.getByTestId("compare-align-events").click();
  await expect(page.getByTestId("compare-offset")).toHaveText("+0.000 s", {
    timeout: 10_000,
  });
  await page.keyboard.press("Escape");

  // A Plot draws its path from both, each labelled with its slot.
  await addPanel(page, "Plot");
  const start = page.getByTestId("path-start").getByTestId("path-field");
  await start.fill("/slow.at_ms");
  await start.press("Enter");
  await expect(page.getByTestId("plot-slot")).toHaveText(["A", "B"]);
  // Read under the pointer: lined up, the same run reads the same from both.
  await page.getByTestId("playback-track").focus();
  await page.keyboard.press("End");
  const body = page.getByTestId("plot-body");
  const plotBox = await body.boundingBox();
  if (!plotBox) throw new Error("the plot is not on screen");
  await page.mouse.move(
    plotBox.x + plotBox.width * 0.6,
    plotBox.y + plotBox.height / 2,
  );
  const readout = (path: string) =>
    page.locator(`[data-testid="plot-readout"][data-path="${path}"]`);
  await expect(readout("//B/slow.at_ms")).toHaveText(/\d/, {
    timeout: 15_000,
  });
  await expect(readout("/slow.at_ms")).toHaveText(/\d/);
  expect(await readout("//B/slow.at_ms").textContent()).toBe(
    await readout("/slow.at_ms").textContent(),
  );
  await page.screenshot({ path: "test-results/timeline-compare-plot.png" });

  // Let go, the first is alone again.
  await openCompare(page);
  await page.getByTestId("compare-stop").click();
  await expect(page.getByTestId("timeline")).toContainText("35 topics", {
    timeout: 10_000,
  });
  await expect(page.getByTestId("plot-slot")).toHaveCount(0);
});

/** What `fixtures/read_export.py` finds in `copy`, against `original` over the range. */
function readExport(
  original: string,
  copy: string,
  fromMs: number,
  toMs: number,
) {
  const out = execFileSync(
    "uv",
    [
      "run",
      "--with",
      "mcap==1.6.0",
      "python",
      "-I",
      path.join(__dirname, "fixtures", "read_export.py"),
      original,
      copy,
      String(fromMs),
      String(toMs),
    ],
    { encoding: "utf8" },
  );
  return JSON.parse(out.trim().split("\n").at(-1) ?? "{}");
}

test("a range is exported to a new MCAP file with every topic or those chosen, each message as it was, and the recording left as it was", async ({
  page,
}) => {
  const original = recording("export");
  const before = execFileSync("shasum", [original], { encoding: "utf8" });
  const canvas = await openTimeline(page, "export");
  await pause(page);
  const box = await canvas.boundingBox();
  if (!box) throw new Error("the tracks are not on screen");
  const ruler = box.y + 12;

  // A range from about 2 s to about 4 s, over the `lift` event and none of the dropout.
  const at = Math.round(await xOf(canvas, 2_000));
  const to = Math.round(await xOf(canvas, 4_000));
  await page.mouse.move(at, ruler);
  await page.mouse.down();
  for (let x = at; x <= to; x += 30) await page.mouse.move(x, ruler);
  await page.mouse.move(to, ruler);
  await page.mouse.up();
  await expect.poll(() => rangeShown(canvas)).not.toBeNull();
  const range = await rangeShown(canvas);
  if (!range) throw new Error("no range");

  // From the range's menu: every topic, to a file beside the recording, named for it.
  await page.getByTestId("playback-range-menu").click();
  await page.getByTestId("playback-range-export").click();
  const popup = page.getByTestId("export-popup");
  await expect(popup).toBeVisible();
  const field = page.getByTestId("export-path");
  const suggested = await field.inputValue();
  expect(suggested).toBe(
    path.join(
      path.dirname(original),
      `export-${(range.fromMs / 1000).toFixed(3)}-${(range.toMs / 1000).toFixed(3)}.mcap`,
    ),
  );
  await page.getByTestId("export-start").click();
  const progress = page.getByTestId("export-progress");
  await expect(progress).toHaveAttribute("data-state", "done", {
    timeout: 15_000,
  });
  await expect(page.getByTestId("export-written")).toHaveText(
    path.basename(suggested),
  );
  await page.screenshot({ path: "test-results/timeline-export.png" });

  const every = readExport(original, suggested, range.fromMs, range.toMs);
  expect(every).toMatchObject({
    same_messages: true,
    same_kinds: true,
    records: ["lift", "made by"],
    indexed: true,
    compression: ["zstd"],
  });
  expect(every.messages).toBe(every.expected);
  expect(Object.keys(every.counts)).toHaveLength(35);
  await expect(progress).toHaveAttribute(
    "data-messages",
    String(every.messages),
  );

  // Exporting to the same file again is refused until replacing it is asked for.
  await page.getByTestId("export-start").click();
  await expect(progress).toHaveAttribute("data-state", "failed");
  await expect(progress).toContainText("already exists");

  // With Shift-Command-E and two topics chosen, to another file.
  await page.keyboard.press("Escape");
  await expect(popup).toHaveCount(0);
  await page.keyboard.press(`Shift+${MOD}+E`);
  await expect(popup).toBeVisible();
  await page.getByTestId("export-choose").click();
  await popup.getByRole("button", { name: "None", exact: true }).click();
  for (const topic of ["/steady", "/slow"])
    await page
      .locator(`[data-testid="export-topic"][data-topic="${topic}"]`)
      .click();
  const two = path.join(path.dirname(original), "export-two-topics.mcap");
  await field.fill(two);
  // What was said of the file asked for before is gone once another is asked for.
  await expect(progress).toHaveCount(0);
  await page.screenshot({ path: "test-results/timeline-export-topics.png" });
  await page.getByTestId("export-start").click();
  await expect(progress).toHaveAttribute("data-state", "done", {
    timeout: 15_000,
  });
  const chosen = readExport(original, two, range.fromMs, range.toMs);
  expect(Object.keys(chosen.counts).sort()).toEqual(["/slow", "/steady"]);
  expect(chosen.counts["/steady"]).toBe(every.counts["/steady"]);
  expect(chosen.counts["/slow"]).toBe(every.counts["/slow"]);

  // The recording itself is as it was.
  expect(execFileSync("shasum", [original], { encoding: "utf8" })).toBe(before);
});
