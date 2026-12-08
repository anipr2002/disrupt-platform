import { execFileSync } from "node:child_process";
import {
  copyFileSync,
  existsSync,
  mkdtempSync,
  readdirSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { addPanel, openRecording } from "./live-helpers";

/**
 * A range of a recording exported as a video, through the engine of
 * `playwright.live.config.ts`, on the recording `e2e/fixtures/make_timeline_recording.py`
 * writes (its `/video/camera` is red for the first five seconds, then green), with the
 * camera in an Image panel: written to a GIF and an MP4 and read back by ffprobe and
 * ffmpeg, frame by frame. MP4 fetches Cisco's OpenH264 once into `target/e2e-codecs`,
 * which needs the internet the first time.
 */

const RED = [239, 68, 68] as const;
const GREEN = [34, 197, 94] as const;

function recording(name: string): string {
  process.env.DISRUPT_E2E_VIDEO_RECORDING ??= mkdtempSync(
    path.join(tmpdir(), "disrupt-e2e-video-"),
  );
  const folder = process.env.DISRUPT_E2E_VIDEO_RECORDING;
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

async function playbackMs(page: Page): Promise<number> {
  return Number(await page.getByTestId("playback-time").textContent()) * 1000;
}

/** Steps the playhead to `ms` half a second a press, waiting for each to land. */
async function stepTo(page: Page, ms: number) {
  for (;;) {
    const at = Math.round(await playbackMs(page));
    if (at >= ms) return;
    await page.keyboard.press("Alt+ArrowRight");
    await expect
      .poll(async () => Math.round(await playbackMs(page)))
      .toBe(Math.min(ms, at + 500));
  }
}

/**
 * Opens a copy of the recording with the camera in an Image panel, and the range from
 * 4.5 s to 5.5 s, over the camera's change from red to green.
 */
async function openWithRange(page: Page, name: string) {
  await openRecording(page, recording(name));
  const play = page.getByTestId("play");
  if ((await play.getAttribute("aria-label")) === "Pause") await play.click();
  await addPanel(page, "Image");
  const field = page.getByTestId("path-start").getByTestId("path-field");
  await field.fill("/video/camera");
  await field.press("Enter");
  const toggle = page.getByTestId("timeline-toggle");
  if ((await toggle.getAttribute("aria-expanded")) !== "true")
    await toggle.click();
  const canvas = page.getByTestId("timeline-canvas");
  await expect(canvas).toHaveAttribute("data-answers", /^[1-9]/, {
    timeout: 10_000,
  });
  await canvas.focus();
  await page.keyboard.press("Home");
  await stepTo(page, 4_500);
  await page.keyboard.press("i");
  await stepTo(page, 5_500);
  await page.keyboard.press("o");
  await expect(page.getByTestId("playback-range-length")).toHaveText("1.000");
}

/** The popover, opened from the range's menu. */
async function openVideo(page: Page) {
  await page.getByTestId("playback-range-menu").click();
  await page.getByTestId("playback-range-video").click();
  const popup = page.getByTestId("video-popup");
  await expect(popup).toBeVisible();
  return popup;
}

/** The size the popover says the video will be. */
async function summarySize(page: Page) {
  const text = (await page.getByTestId("video-summary").textContent()) ?? "";
  const match = /(\d+) × (\d+)/.exec(text);
  if (!match) throw new Error(`no size in ${text}`);
  return { width: Number(match[1]), height: Number(match[2]) };
}

/** What ffprobe reads of a video: codec, size, frames, rate. */
function probe(file: string) {
  const out = execFileSync(
    "ffprobe",
    [
      "-v",
      "error",
      "-count_frames",
      "-select_streams",
      "v:0",
      "-show_entries",
      "stream=codec_name,width,height,nb_read_frames,r_frame_rate",
      "-of",
      "json",
      file,
    ],
    { encoding: "utf8" },
  );
  const stream = JSON.parse(out).streams[0];
  return {
    codec: stream.codec_name as string,
    width: Number(stream.width),
    height: Number(stream.height),
    frames: Number(stream.nb_read_frames),
    rate: stream.r_frame_rate as string,
  };
}

/** How many pixels of frame `n` of `file` are within `near` of `colour`. */
function pixelsNear(
  file: string,
  n: number,
  colour: readonly [number, number, number],
  near: number,
): number {
  const rgb = execFileSync(
    "ffmpeg",
    [
      "-v",
      "error",
      "-i",
      file,
      "-vf",
      `select=eq(n\\,${n})`,
      "-vframes",
      "1",
      "-f",
      "rawvideo",
      "-pix_fmt",
      "rgb24",
      "-",
    ],
    { maxBuffer: 64 * 1024 * 1024 },
  );
  let count = 0;
  for (let i = 0; i + 2 < rgb.length; i += 3) {
    if (
      Math.abs(rgb[i] - colour[0]) <= near &&
      Math.abs(rgb[i + 1] - colour[1]) <= near &&
      Math.abs(rgb[i + 2] - colour[2]) <= near
    )
      count += 1;
  }
  return count;
}

test("a range is exported as a GIF of the dashboard, a frame for each step, showing what the camera showed then", async ({
  page,
}) => {
  test.setTimeout(120_000);
  await openWithRange(page, "video-gif");
  const popup = await openVideo(page);
  await page.getByTestId("video-format-gif").click();
  await page.getByTestId("video-size-w480").click();
  await page.getByTestId("video-fps-10").click();
  const size = await summarySize(page);
  await expect(page.getByTestId("video-summary")).toContainText("11 frames");
  const field = page.getByTestId("video-path");
  const to = (await field.inputValue()).replace(/\.gif$/, "-camera.gif");
  await field.fill(to);
  await page.screenshot({ path: "test-results/video-export-popover.png" });
  await page.getByTestId("video-start").click();

  const progress = popup.getByTestId("video-progress");
  await expect(progress).toHaveAttribute("data-state", "done", {
    timeout: 60_000,
  });
  await expect(progress).toHaveAttribute("data-frames", "11");
  await page.screenshot({ path: "test-results/video-export-gif-done.png" });

  expect(probe(to)).toMatchObject({
    codec: "gif",
    width: 480,
    height: size.height,
    frames: 11,
  });
  // 4.5 s: the camera's red; 5.5 s: its green, and no red left.
  expect(pixelsNear(to, 0, RED, 24)).toBeGreaterThan(1_000);
  expect(pixelsNear(to, 0, GREEN, 24)).toBe(0);
  expect(pixelsNear(to, 10, GREEN, 24)).toBeGreaterThan(1_000);
  expect(pixelsNear(to, 10, RED, 24)).toBe(0);
  // The playhead is back where it was before the export.
  await expect.poll(() => playbackMs(page)).toBe(5_500);

  // The same file again is refused until replacing it is asked for.
  await page.getByTestId("video-start").click();
  await expect(progress).toHaveAttribute("data-state", "failed");
  await expect(progress).toContainText("already exists");
  await page.getByTestId("video-replace").click();
  await expect(progress).toHaveAttribute("data-state", "done", {
    timeout: 60_000,
  });
});

test("a range is exported as an MP4 in H.264 at the size and rate chosen, through Cisco's library", async ({
  page,
}) => {
  test.setTimeout(180_000);
  await openWithRange(page, "video-mp4");
  const popup = await openVideo(page);
  await page.getByTestId("video-size-720p").click();
  await page.getByTestId("video-fps-24").click();
  const size = await summarySize(page);
  await expect(page.getByTestId("video-summary")).toContainText("25 frames");
  const field = page.getByTestId("video-path");
  const to = await field.inputValue();
  expect(to.endsWith(".mp4")).toBe(true);
  await page.getByTestId("video-start").click();

  const progress = popup.getByTestId("video-progress");
  // The first MP4 may fetch Cisco's library before its first frame.
  await expect(progress).toHaveAttribute("data-state", "done", {
    timeout: 120_000,
  });

  expect(probe(to)).toEqual({
    codec: "h264",
    width: size.width,
    height: 720,
    frames: 25,
    rate: "24/1",
  });
  expect(pixelsNear(to, 0, RED, 32)).toBeGreaterThan(1_000);
  expect(pixelsNear(to, 24, GREEN, 32)).toBeGreaterThan(1_000);
});

test("cancelling a video leaves nothing behind", async ({ page }) => {
  test.setTimeout(180_000);
  await openWithRange(page, "video-cancel");
  const popup = await openVideo(page);
  await page.getByTestId("video-fps-60").click();
  const field = page.getByTestId("video-path");
  const to = (await field.inputValue()).replace(/\.mp4$/, "-cancelled.mp4");
  await field.fill(to);
  await page.getByTestId("video-start").click();
  const progress = popup.getByTestId("video-progress");
  await expect(progress).toContainText(/Frame [3-9]/, { timeout: 120_000 });
  await page.getByTestId("video-cancel").click();

  await expect(progress).toHaveAttribute("data-state", "cancelled");
  const name = path.basename(to);
  expect(
    readdirSync(path.dirname(to)).filter((entry) => entry.includes(name)),
  ).toEqual([]);
  expect(existsSync(to) && statSync(to).size).toBe(false);
});

/** The median and 95th percentile of `values`. */
function spread(values: number[]) {
  const sorted = [...values].sort((a, b) => a - b);
  const at = (q: number) =>
    sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))] ?? 0;
  return {
    median: Math.round(at(0.5) * 10) / 10,
    p95: Math.round(at(0.95) * 10) / 10,
  };
}

test("speed: a 10 s range of a Plot, an Image and a 3D panel, as MP4 and as GIF", async ({
  page,
}) => {
  test.skip(!process.env.BENCH_VIDEO, "set BENCH_VIDEO=1 to measure");
  // Seconds of range; 10 unless `BENCH_VIDEO_S` says otherwise.
  const seconds = Number(process.env.BENCH_VIDEO_S ?? 10);
  test.setTimeout(900_000);
  await openRecording(page, recording("video-bench"));
  const play = page.getByTestId("play");
  if ((await play.getAttribute("aria-label")) === "Pause") await play.click();
  for (const [type, topic] of [
    ["Plot", "/steady.at_ms"],
    ["Image", "/video/camera"],
    ["3D", null],
  ] as const) {
    await addPanel(page, type);
    if (topic) {
      const field = page.getByTestId("path-start").getByTestId("path-field");
      await field.fill(topic);
      await field.press("Enter");
    }
  }
  const toggle = page.getByTestId("timeline-toggle");
  if ((await toggle.getAttribute("aria-expanded")) !== "true")
    await toggle.click();
  const canvas = page.getByTestId("timeline-canvas");
  await expect(canvas).toHaveAttribute("data-answers", /^[1-9]/, {
    timeout: 10_000,
  });
  await canvas.focus();
  await page.keyboard.press("Home");
  await stepTo(page, 2_000);
  await page.keyboard.press("i");
  await stepTo(page, 2_000 + seconds * 1_000);
  await page.keyboard.press("o");
  await expect(page.getByTestId("playback-range-length")).toHaveText(
    `${seconds}.000`,
  );
  await page.screenshot({ path: "test-results/video-export-bench.png" });

  const results: Record<string, unknown> = {};
  for (const [format, sizeId, fps] of [
    ["mp4", "1080p", 30],
    ["gif", "w640", 15],
  ] as const) {
    const popup = await openVideo(page);
    await page.getByTestId(`video-format-${format}`).click();
    await page.getByTestId(`video-size-${sizeId}`).click();
    await page.getByTestId(`video-fps-${fps}`).click();
    const size = await summarySize(page);
    const field = page.getByTestId("video-path");
    const to = (await field.inputValue()).replace(/\.(mp4|gif)$/, `-bench.$1`);
    await field.fill(to);
    await page.evaluate(() => {
      (window as { __measureVideoExport?: unknown }).__measureVideoExport = [];
    });
    const began = Date.now();
    await page.getByTestId("video-start").click();
    const progress = popup.getByTestId("video-progress");
    await expect(progress).toHaveAttribute("data-state", "done", {
      timeout: 600_000,
    });
    const wallMs = Date.now() - began;
    const costs = await page.evaluate(
      () =>
        (
          window as {
            __measureVideoExport?: {
              stepMs: number;
              settleMs: number;
              paintMs: number;
              sendMs: number;
            }[];
          }
        ).__measureVideoExport ?? [],
    );
    writeFileSync(
      `test-results/video-export-costs-${format}.json`,
      JSON.stringify(costs),
    );
    const frames = Number(await progress.getAttribute("data-frames"));
    expect(frames).toBe(fps * seconds + 1);
    results[format] = {
      size: `${size.width}x${size.height}`,
      fps,
      frames,
      wallMs,
      framesPerSecond: Math.round((frames / wallMs) * 10_000) / 10,
      fileBytes: statSync(to).size,
      totalMs: spread(
        costs.map((c) => c.stepMs + c.settleMs + c.paintMs + c.sendMs),
      ),
      stepMs: spread(costs.map((c) => c.stepMs)),
      settleMs: spread(costs.map((c) => c.settleMs)),
      paintMs: spread(costs.map((c) => c.paintMs)),
      sendMs: spread(costs.map((c) => c.sendMs)),
    };
    await page.keyboard.press("Escape");
  }
  console.log(`video export bench: ${JSON.stringify(results, null, 2)}`);
});
