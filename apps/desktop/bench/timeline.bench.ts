/**
 * How fast the timeline is on a large recording: `playwright.timeline-bench.config.ts`
 * says how to run it.
 *
 * Opens the recording `timeline_bench` writes and measures, in the page so Playwright's
 * own round trips do not count: the time from summoning the timeline to its first
 * counts drawn; with every kind of track on (a value's envelope, the log's ticks, a
 * camera's filmstrip, where the recording has them), how far apart frames were while
 * the tracks are zoomed in and out and panned, one wheel step a frame, for four seconds;
 * and the engine's resident memory after. Results are printed and saved under
 * `bench-results/timeline.json`.
 */

import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { expect, test } from "@playwright/test";

const ENGINE_PORT = process.env.BENCH_TIMELINE_ENGINE_PORT ?? "4845";
const PAGE = `/?port=${ENGINE_PORT}&token=timeline`;
/** Whether the recording is compared with a second, as two runs are. */
const COMPARE = process.env.BENCH_TIMELINE_COMPARE === "1";
const FOLDER = process.env.BENCH_TIMELINE_FOLDER ?? "";

function recording(): string {
  if (!existsSync(FOLDER))
    throw new Error(`no recording: run timeline_bench into ${FOLDER} first`);
  const file = readdirSync(FOLDER)
    .filter((name) => name.endsWith(".mcap"))
    .sort()
    .at(-1);
  if (!file) throw new Error(`no .mcap in ${FOLDER}`);
  return path.join(FOLDER, process.env.BENCH_TIMELINE_FILE ?? file);
}

/** The engine's resident memory, in MB, by the process listening on its port. */
function engineMb(): number {
  const pid = execFileSync("lsof", [
    "-ti",
    `tcp:${ENGINE_PORT}`,
    "-sTCP:LISTEN",
  ])
    .toString()
    .trim()
    .split("\n")[0];
  const kb = Number(
    execFileSync("ps", ["-o", "rss=", "-p", pid]).toString().trim(),
  );
  return kb / 1024;
}

const quantile = (sorted: number[], q: number) =>
  sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))] ?? 0;

test("the timeline on 1.3 million messages: first draw, frame gaps, memory", async ({
  page,
}) => {
  const file = recording();
  await page.goto(PAGE);
  await page.getByTestId("source-kind-files").click();
  await page.getByTestId("source-paths").fill(file);
  await page.getByTestId("bridge-connect").click();
  await expect(page.getByTestId("live")).toHaveAttribute(
    "data-state",
    "connected",
    { timeout: 30_000 },
  );
  const play = page.getByTestId("play");
  await expect(play).toBeVisible();
  if ((await play.getAttribute("aria-label")) === "Pause") await play.click();
  const toggle = page.getByTestId("timeline-toggle");
  if ((await toggle.getAttribute("aria-expanded")) === "true") {
    await toggle.click();
    await expect(page.getByTestId("timeline")).toHaveCount(0);
  }
  const memoryBefore = engineMb();

  // From the press to the first counts drawn, timed in the page: of the timeline
  // summoned, or compared, of pressing Compare, which opens the second recording beside
  // the first and the timeline with both.
  if (COMPARE) {
    await page.getByTestId("compare").click();
    await page
      .getByTestId("compare-paths")
      .fill(process.env.BENCH_TIMELINE_COMPARE_FILE ?? file);
  }
  const firstDrawMs = await page.evaluate(
    (compare) =>
      new Promise<number>((resolve) => {
        const started = performance.now();
        const look = () => {
          const canvas = document.querySelector<HTMLCanvasElement>(
            '[data-testid="timeline-canvas"]',
          );
          const both =
            !compare ||
            document.querySelector(
              '[data-testid="timeline-row"][data-topic^="//B/"]',
            );
          if (canvas && both && Number(canvas.dataset.answers ?? 0) > 0) {
            // The frame that draws them.
            requestAnimationFrame(() => resolve(performance.now() - started));
            return;
          }
          requestAnimationFrame(look);
        };
        document
          .querySelector<HTMLElement>(
            compare
              ? '[data-testid="compare-open"]'
              : '[data-testid="timeline-toggle"]',
          )
          ?.click();
        requestAnimationFrame(look);
      }),
    COMPARE,
  );

  // Every kind of track on, where the recording has it and the app draws it.
  const canvas = page.getByTestId("timeline-canvas");
  const extras: string[] = [];
  const envelope = page.locator(
    '[data-testid="timeline-row"][data-envelope]:not([data-envelope=""])',
  );
  const setUp = process.env.BENCH_TIMELINE_SETUP;
  if (setUp !== "none") {
    const names = page.getByTestId("timeline-names");
    // The log and the camera pinned to the top, beside the value's track, so every
    // kind of track is in view while the tracks zoom.
    for (const topic of ["/camera", "/rosout"]) {
      const row = page.locator(
        `[data-testid="timeline-row"][data-topic="${topic}"]`,
      );
      await names.evaluate((n) => n.scrollTo(0, 1e6));
      if ((await row.count()) === 0) continue;
      await row.click({ button: "right" });
      await page.getByTestId("timeline-row-pin").click();
    }
    await names.evaluate((n) => n.scrollTo(0, 0));
    const row = page.locator(
      '[data-testid="timeline-row"][data-topic="/bench/1000hz/0"]',
    );
    await row.click({ button: "right" });
    await page.getByTestId("timeline-row-value").click();
    const field = page.getByTestId("timeline-value-path");
    await field.fill("/bench/1000hz/0.v");
    await field.press("Enter");
    await expect(envelope.first()).toBeVisible({ timeout: 60_000 });
    extras.push("envelope");
    for (const [kind, marked] of [
      ["logs", '[data-testid="timeline-row"][data-drawn="logs"]'],
      ["filmstrip", '[data-testid="timeline-row"][data-film]'],
    ]) {
      try {
        await expect(page.locator(marked).first()).toBeAttached({
          timeout: 15_000,
        });
        extras.push(kind);
      } catch {
        // Not in this recording.
      }
    }
  }
  await page.waitForTimeout(1_000);

  // Zoom in, out, and pan, one wheel step a frame, timing every frame.
  const gaps = await canvas.evaluate(
    (element) =>
      new Promise<number[]>((resolve) => {
        const box = element.getBoundingClientRect();
        const times: number[] = [];
        const started = performance.now();
        const step = (now: number) => {
          times.push(now);
          const t = now - started;
          const x = box.left + box.width * 0.4;
          const y = box.top + 60;
          const zoom = (deltaY: number) =>
            element.dispatchEvent(
              new WheelEvent("wheel", {
                deltaY,
                ctrlKey: true,
                clientX: x,
                clientY: y,
                bubbles: true,
                cancelable: true,
              }),
            );
          if (t < 1_500) zoom(-8);
          else if (t < 3_000) zoom(8);
          else
            element.dispatchEvent(
              new WheelEvent("wheel", {
                deltaX: 6,
                clientX: x,
                clientY: y,
                bubbles: true,
                cancelable: true,
              }),
            );
          if (t < 4_000) requestAnimationFrame(step);
          else resolve(times.slice(1).map((v, i) => v - times[i]));
        };
        requestAnimationFrame(step);
      }),
  );
  await page.screenshot({ path: "test-results/timeline-bench.png" });
  const memoryAfter = engineMb();

  const sorted = [...gaps].sort((a, b) => a - b);
  const result = {
    file: path.basename(file),
    compared: COMPARE,
    on: extras,
    firstDrawMs: Number(firstDrawMs.toFixed(1)),
    frames: gaps.length,
    gapMedianMs: Number(quantile(sorted, 0.5).toFixed(1)),
    gapP95Ms: Number(quantile(sorted, 0.95).toFixed(1)),
    gapWorstMs: Number((sorted.at(-1) ?? 0).toFixed(1)),
    over25Ms: gaps.filter((g) => g > 25).length,
    engineMbBefore: Number(memoryBefore.toFixed(0)),
    engineMbAfter: Number(memoryAfter.toFixed(0)),
  };
  console.table(result);
  mkdirSync("bench-results", { recursive: true });
  writeFileSync(
    COMPARE
      ? "bench-results/timeline-compare.json"
      : "bench-results/timeline.json",
    `${JSON.stringify(result, null, 2)}\n`,
  );
  expect(gaps.length).toBeGreaterThan(30);
});
