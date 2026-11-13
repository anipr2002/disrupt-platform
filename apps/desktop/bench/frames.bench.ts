/**
 * How smoothly the plots run while someone uses them.
 *
 * Opens the production build with several full plots, then works through a script:
 * watching live data, a wider window, the pointer over the plots, panning through
 * history and zooming. For each part it records how far apart the browser's frames
 * were (what a person sees as smoothness), how long the app's own work took each
 * frame, how many fresh frames of data arrived, and how old the newest sample was when
 * drawn. Results are printed as a table and saved under `bench-results/`.
 */

import { mkdirSync, writeFileSync } from "node:fs";
import { expect, type Page, test } from "@playwright/test";
import { Rolling } from "../src/components/trace-panel/stats";
import { DataLink } from "../src/lib/datalink/client";
import { type Layout, serializeLayout } from "../src/lib/workbench/layout";

const PLOTS = Number(process.env.BENCH_PLOTS ?? 6);
const PER_PLOT = 8;
const PHASE_MS = 10_000;
/** A frame this late at 60 Hz means at least one refresh was missed. */
const LATE_MS = 25;

/** The names of every signal the benchmark's engine has, in its order. */
async function engineSignals(): Promise<string[]> {
  const link = await DataLink.connect({
    url: "ws://127.0.0.1:4790",
    token: "bench",
  });
  try {
    return (await link.catalog()).signals.map((signal) => signal.name);
  } finally {
    link.close();
  }
}

/** Plots of eight signals each, taking signals in order and starting over if short. */
function benchLayout(names: string[]): Layout {
  const plots = Array.from({ length: PLOTS }, (_, p) => ({
    id: `bench-${p}`,
    signals: Array.from({ length: PER_PLOT }, (_, s) => ({
      name: names[(p * PER_PLOT + s) % names.length],
      slot: s,
    })),
    range: { mode: "auto" as const },
  }));
  return { plots, active: plots[0].id };
}

interface PhaseResult {
  phase: string;
  frames: number;
  intervalP50: number;
  intervalP95: number;
  intervalP99: number;
  latePercent: number;
  dataFramesPerSecond: number;
  workP50: number;
  workP95: number;
  ageP50: number | null;
  ageP95: number | null;
}

/** Starts counting the gaps between the browser's frames. */
const startRecording = (page: Page) =>
  page.evaluate(() => {
    const record = { gaps: [] as number[], on: true };
    (window as unknown as { __bench: typeof record }).__bench = record;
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

const stopRecording = (page: Page) =>
  page.evaluate(() => {
    const record = (
      window as unknown as { __bench: { gaps: number[]; on: boolean } }
    ).__bench;
    record.on = false;
    return record.gaps;
  });

const hudNumber = async (page: Page, name: string) => {
  const text = await page.locator("footer").getAttribute(`data-${name}`);
  return text ? Number(text) : null;
};

async function phase(
  page: Page,
  name: string,
  act: (until: number) => Promise<void>,
): Promise<PhaseResult> {
  const framesBefore = Number(
    await page.getByTestId("hud-frames").textContent(),
  );
  await startRecording(page);
  const started = Date.now();
  await act(started + PHASE_MS);
  const gaps = await stopRecording(page);
  const seconds = (Date.now() - started) / 1000;
  const framesAfter = Number(
    await page.getByTestId("hud-frames").textContent(),
  );

  const rolling = new Rolling(gaps.length);
  for (const gap of gaps) rolling.add(gap);
  const round = (value: number | null) =>
    value === null ? null : Math.round(value * 100) / 100;
  return {
    phase: name,
    frames: gaps.length,
    intervalP50: round(rolling.percentile(50)) ?? 0,
    intervalP95: round(rolling.percentile(95)) ?? 0,
    intervalP99: round(rolling.percentile(99)) ?? 0,
    latePercent:
      round((gaps.filter((gap) => gap > LATE_MS).length / gaps.length) * 100) ??
      0,
    dataFramesPerSecond: round((framesAfter - framesBefore) / seconds) ?? 0,
    workP50: round(await hudNumber(page, "work-p50")) ?? 0,
    workP95: round(await hudNumber(page, "work-p95")) ?? 0,
    ageP50: round(await hudNumber(page, "age-p50")),
    ageP95: round(await hudNumber(page, "age-p95")),
  };
}

/**
 * Scrolls over the plots once every frame from inside the page, as a trackpad does.
 * Driving it from the test instead would wait on a round trip per event and change
 * the view only about thirty times a second, which measures the script, not the app.
 *
 * "pan" scrolls sideways, back through history for the first half and forwards for
 * the second. "zoom" holds Control and zooms in for a second, out for a second, and
 * so on.
 */
const scrollEveryFrame = (
  page: Page,
  durationMs: number,
  kind: "pan" | "zoom",
) =>
  page.evaluate(
    async ({ durationMs, kind }) => {
      const view = document.querySelector('[data-testid="trace-view"]');
      if (!view) throw new Error("the plots are not on screen");
      const box = view.getBoundingClientRect();
      const end = performance.now() + durationMs;
      const turn = end - durationMs / 2;
      let frame = 0;
      while (performance.now() < end) {
        await new Promise((resolve) => requestAnimationFrame(resolve));
        const at = {
          clientX: box.x + box.width / 2,
          clientY: box.y + box.height / 2,
          bubbles: true,
          cancelable: true,
        };
        const zoomingIn = Math.floor(frame++ / 60) % 2 === 0;
        view.dispatchEvent(
          kind === "pan"
            ? new WheelEvent("wheel", {
                ...at,
                deltaX: performance.now() < turn ? -40 : 40,
              })
            : new WheelEvent("wheel", {
                ...at,
                ctrlKey: true,
                deltaY: zoomingIn ? -20 : 20,
              }),
        );
      }
    },
    { durationMs, kind },
  );

const idle = (page: Page) => async (until: number) => {
  await page.waitForTimeout(until - Date.now());
};

test("frames while working through the plots", async ({ page }) => {
  const names = await engineSignals();
  await page.addInitScript(
    (saved) => {
      localStorage.setItem("disrupt.layout.v1", saved);
      localStorage.setItem("disrupt.signal-list.v1", "hidden");
    },
    serializeLayout(benchLayout(names)),
  );
  await page.goto("/?port=4790&token=bench");
  await expect
    .poll(
      async () => Number(await page.getByTestId("hud-frames").textContent()),
      {
        timeout: 30_000,
      },
    )
    .toBeGreaterThan(10);

  const view = page.getByTestId("trace-view");
  const box = await view.boundingBox();
  if (!box) throw new Error("the plots are not on screen");
  const middleY = box.y + box.height / 2;
  const results: PhaseResult[] = [];

  results.push(await phase(page, "live, 10 s window", idle(page)));

  await page.getByRole("button", { name: "5 min" }).click();
  results.push(await phase(page, "live, 5 min window", idle(page)));

  await page.getByRole("button", { name: "10 s" }).click();
  results.push(
    await phase(page, "live, pointer reading values", async (until) => {
      let x = 0;
      while (Date.now() < until) {
        x = (x + 7) % box.width;
        await page.mouse.move(box.x + x, middleY);
        await page.waitForTimeout(16);
      }
    }),
  );

  await page.getByRole("button", { name: "5 min" }).click();
  results.push(
    await phase(page, "panning through history, 5 min window", (until) =>
      scrollEveryFrame(page, until - Date.now(), "pan"),
    ),
  );

  results.push(
    await phase(page, "zooming in and out", (until) =>
      scrollEveryFrame(page, until - Date.now(), "zoom"),
    ),
  );

  const workload = {
    profile: process.env.BENCH_PROFILE ?? "uniform",
    signals: names.length,
    rateHz: Number(process.env.BENCH_RATE_HZ ?? 1000),
    historyS: Number(process.env.BENCH_HISTORY_S ?? 600),
    plots: PLOTS,
    signalsOnScreen: PLOTS * PER_PLOT,
    viewport: "1600×1000 CSS px at 2× (3200 device px wide)",
    browser: test.info().project.use.browserName ?? "webkit",
    headless: test.info().project.use.headless ?? true,
  };
  mkdirSync("bench-results", { recursive: true });
  const file = `bench-results/frames-${new Date().toISOString().replace(/[:.]/g, "-")}.json`;
  writeFileSync(file, JSON.stringify({ workload, results }, null, 2));

  const ms = (value: number | null) =>
    value === null ? "–" : value.toFixed(1);
  console.log(
    [
      "",
      `Workload: ${JSON.stringify(workload)}`,
      "",
      "| phase | frame gap p50 / p95 / p99 (ms) | late frames | data frames/s | app work p50 / p95 (ms) | sample age p50 / p95 (ms) |",
      "|---|---|---|---|---|---|",
      ...results.map(
        (r) =>
          `| ${r.phase} | ${ms(r.intervalP50)} / ${ms(r.intervalP95)} / ${ms(r.intervalP99)} | ${r.latePercent.toFixed(1)} % | ${r.dataFramesPerSecond.toFixed(0)} | ${ms(r.workP50)} / ${ms(r.workP95)} | ${ms(r.ageP50)} / ${ms(r.ageP95)} |`,
      ),
      "",
      `Saved to ${file}`,
    ].join("\n"),
  );
});
