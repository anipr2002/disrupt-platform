import { execFileSync } from "node:child_process";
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
  for (let i = 0; i < 80; i++) await page.keyboard.press("ArrowRight");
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

  // Zoomed with Cmd and the wheel, around the pointer.
  const pointer = box.x + box.width * 0.25;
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
  await page.getByTestId("timeline-row-hide").click();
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
});

test("a slice Shift-dragged on the tracks is asked about, with what each topic did over it", async ({
  page,
}) => {
  const canvas = await openTimeline(page, "slice");
  await page
    .getByTestId("playback-bar")
    .waitFor()
    .catch(() => {});

  // Shift-dragged from 6 s to 11 s across the tracks, over the dropout of /steady.
  const box = await canvas.boundingBox();
  if (!box) throw new Error("the tracks are not on screen");
  const y = box.y + box.height / 2;
  await page.mouse.move(await xOf(canvas, 6_000), y);
  await page.keyboard.down("Shift");
  await page.mouse.down();
  await page.mouse.move(await xOf(canvas, 11_000), y, { steps: 8 });
  await page.mouse.up();
  await page.keyboard.up("Shift");

  // Drawn on the tracks and said above the names, to the millisecond.
  const from = Number(await canvas.getAttribute("data-slice-from-ms"));
  const to = Number(await canvas.getAttribute("data-slice-to-ms"));
  expect(from).toBeCloseTo(6_000, -2);
  expect(to).toBeCloseTo(11_000, -2);
  const bar = page.getByTestId("timeline-slice");
  await expect(bar.getByTestId("timeline-slice-length")).toHaveText(
    ((to - from) / 1000).toFixed(3),
  );

  // Handed over, the assistant opens with it, and the question goes with its block.
  await bar.getByTestId("timeline-ask").click();
  const assistant = page.getByTestId("assistant");
  await expect(assistant).toBeVisible();
  const chip = assistant
    .getByRole("list", { name: "Slices to ask about" })
    .getByTestId("assistant-slice");
  await expect(chip).toContainText("slice.mcap");
  await assistant.getByTestId("assistant-input").fill("Why did /steady stop?");
  await assistant.getByTestId("assistant-input").press("Enter");
  await expect(assistant.getByTestId("assistant-said").last()).toHaveText(
    "Why did /steady stop?",
  );
  await expect(
    assistant
      .getByRole("list", { name: "Slices asked about" })
      .getByTestId("assistant-slice"),
  ).toContainText("slice.mcap");
  // What it was told of /steady: half its 100 Hz over 5 s, and quiet through the dropout.
  await expect(assistant.getByTestId("assistant-answer").last()).toContainText(
    /Told: \/steady \(demo\.Steady\): 2\d\d messages, [\d.]+ Hz, quiet once, 2\.\d{3} s in all/,
  );
  await page.screenshot({ path: "test-results/timeline-slice.png" });

  // Escape on the tracks lets the slice go.
  await canvas.focus();
  await page.keyboard.press("Escape");
  await expect(bar).toHaveCount(0);
});
