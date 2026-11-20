/**
 * How a camera shown under the plots performs, and what it costs the plots.
 *
 * Connects the benchmark's engine to a viam-server with Disrupt's clock camera, whose
 * every picture says when it was taken, and a sensor of the machine's clock, plotted.
 * Then, for each part of a script (the camera hidden, live, the pointer sweeping
 * across the plots, a recording played back and swept), it records the plots' frame
 * gaps and the app's own work per frame, as the frame benchmark does, and how many
 * new pictures reached the screen a second. Each picture is read back off the canvas
 * as it is drawn, so its latency is from the moment the camera took it, by the
 * camera's own code, to the next frame after it was drawn: not from any time the app
 * reports. Last it records a minute with the camera shown and a minute with it
 * hidden, and gives each recording's size.
 *
 * Results are printed as a table and saved under `bench-results/`.
 */

import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { installClockReader } from "../e2e/clock-camera";
import { Rolling } from "../src/components/trace-panel/stats";
import { DataLink } from "../src/lib/datalink/client";

const ENGINE = { url: "ws://127.0.0.1:4795", token: "video-bench" };
const PORT = 18109;
const ADDRESS = `localhost:${PORT}`;
const ROOT = path.resolve(__dirname, "../../..");
const MODULE = path.join(ROOT, "target/robot-module/disrupt-robot-video-bench");
const WIDTH = Number(process.env.BENCH_CAMERA_WIDTH ?? 1280);
const HEIGHT = Number(process.env.BENCH_CAMERA_HEIGHT ?? 720);
const LATENCY_MS = Number(process.env.BENCH_CAMERA_LATENCY_MS ?? 0);
const RECORD_S = Number(process.env.BENCH_RECORD_S ?? 60);
const PHASE_MS = 10_000;
const LATE_MS = 25;

let viamServer: ChildProcess | null = null;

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

test.beforeAll(async () => {
  execFileSync("go", ["build", "-o", MODULE, "."], {
    cwd: path.join(ROOT, "modules/robot"),
    stdio: "inherit",
  });
  const dir = mkdtempSync(path.join(tmpdir(), "disrupt-bench-video-"));
  const configFile = path.join(dir, "viam.json");
  writeFileSync(
    configFile,
    JSON.stringify({
      network: { bind_address: ADDRESS },
      modules: [{ type: "local", name: "disrupt", executable_path: MODULE }],
      components: [
        {
          name: "clockcam",
          api: "rdk:component:camera",
          model: "disrupt:sim:clockcamera",
          attributes: {
            width: WIDTH,
            height: HEIGHT,
            latency_ms: LATENCY_MS,
          },
        },
        {
          name: "clock1",
          api: "rdk:component:sensor",
          model: "disrupt:sim:clock",
        },
      ],
    }),
  );
  viamServer = spawn("viam-server", ["-config", configFile], {
    stdio: "ignore",
  });
  await expect.poll(() => listening(PORT), { timeout: 60_000 }).toBe(true);
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine()).catch(() => undefined);
  viamServer?.kill("SIGTERM");
});

interface PhaseResult {
  phase: string;
  intervalP50: number;
  intervalP95: number;
  latePercent: number;
  workP50: number;
  workP95: number;
  picturesPerSecond: number;
  latencyP50: number | null;
  latencyP95: number | null;
  /** Pictures whose code did not read back, or whose time the app put elsewhere. */
  misread: number;
}

/**
 * Starts watching the camera's canvas: each new picture is read back at the next
 * frame after it is drawn, and the gaps between the browser's frames are counted.
 */
const startWatching = (page: Page) =>
  page.evaluate(() => {
    const record = {
      gaps: [] as number[],
      latencies: [] as number[],
      pictures: 0,
      misread: 0,
      on: true,
    };
    const w = window as unknown as Record<string, unknown>;
    w.__videoBench = record;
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
    const canvas = document.querySelector(
      '[data-testid="camera-panel-picture"]',
    );
    if (!(canvas instanceof HTMLCanvasElement)) return;
    const read = w.__readClock as (c: HTMLCanvasElement) => number | null;
    const observer = new MutationObserver(() => {
      if (!record.on) {
        observer.disconnect();
        return;
      }
      record.pictures += 1;
      requestAnimationFrame(() => {
        const shownMs = performance.timeOrigin + performance.now();
        const takenMs = read(canvas);
        if (takenMs === null) {
          record.misread += 1;
          return;
        }
        record.latencies.push(shownMs - takenMs);
      });
    });
    observer.observe(canvas, { attributeFilter: ["data-t-ns"] });
  });

const stopWatching = (page: Page) =>
  page.evaluate(() => {
    const record = (window as unknown as Record<string, unknown>)
      .__videoBench as {
      gaps: number[];
      latencies: number[];
      pictures: number;
      misread: number;
      on: boolean;
    };
    record.on = false;
    return record;
  });

const hudNumber = async (page: Page, name: string) => {
  const text = await page.locator("footer").getAttribute(`data-${name}`);
  return text ? Number(text) : 0;
};

async function phase(
  page: Page,
  name: string,
  act: (until: number) => Promise<void>,
  live: boolean,
): Promise<PhaseResult> {
  await startWatching(page);
  const started = Date.now();
  await act(started + PHASE_MS);
  const record = await stopWatching(page);
  const seconds = (Date.now() - started) / 1000;
  const gaps = new Rolling(Math.max(1, record.gaps.length));
  for (const gap of record.gaps) gaps.add(gap);
  const latencies = new Rolling(Math.max(1, record.latencies.length));
  for (const latency of record.latencies) latencies.add(latency);
  const round = (value: number | null) =>
    value === null ? null : Math.round(value * 10) / 10;
  return {
    phase: name,
    intervalP50: round(gaps.percentile(50)) ?? 0,
    intervalP95: round(gaps.percentile(95)) ?? 0,
    latePercent:
      round(
        (record.gaps.filter((gap) => gap > LATE_MS).length /
          Math.max(1, record.gaps.length)) *
          100,
      ) ?? 0,
    workP50: round(await hudNumber(page, "work-p50")) ?? 0,
    workP95: round(await hudNumber(page, "work-p95")) ?? 0,
    picturesPerSecond: round(record.pictures / seconds) ?? 0,
    // Only live pictures have a latency worth stating; one of a moment past is old by
    // design.
    latencyP50: live ? round(latencies.percentile(50)) : null,
    latencyP95: live ? round(latencies.percentile(95)) : null,
    misread: record.misread,
  };
}

const idle = (page: Page) => async (until: number) => {
  await page.waitForTimeout(until - Date.now());
};

/** Sweeps the pointer back and forth across the first plot until `until`. */
const sweep = (page: Page) => async (until: number) => {
  const plot = page.getByTestId("plot-body").first();
  const box = await plot.boundingBox();
  if (!box) throw new Error("the plot is not on screen");
  let x = 0;
  let step = 7;
  while (Date.now() < until) {
    x += step;
    if (x >= box.width - 1 || x <= 1) step = -step;
    await page.mouse.move(box.x + x, box.y + box.height / 2);
    await page.waitForTimeout(16);
  }
  // Off the plots altogether, so the camera goes back to live.
  await page.mouse.move(1, 1);
};

/** Records for `seconds` under `name` and gives the recording's size in bytes. */
async function recordFor(name: string, seconds: number): Promise<number> {
  await engine((link) => link.record(name));
  await new Promise((resolve) => setTimeout(resolve, seconds * 1000));
  await engine((link) => link.endRecording());
  const files = await engine((link) => link.recordings());
  const file = files.find((f) => f.name === name);
  if (!file) throw new Error(`no recording called ${name}`);
  return file.bytes;
}

test("a camera under the plots", async ({ page }) => {
  await installClockReader(page);
  await engine((link) => link.connectMachine(ADDRESS));
  await page.addInitScript(() => {
    localStorage.setItem("disrupt.signal-list.v1", "hidden");
  });
  await page.goto("/?port=4795&token=video-bench#/timeline");
  await expect(page.getByTestId("machine")).toHaveAttribute(
    "data-state",
    "connected",
    { timeout: 30_000 },
  );
  await expect
    .poll(
      async () => Number(await page.getByTestId("hud-frames").textContent()),
      { timeout: 30_000 },
    )
    .toBeGreaterThan(10);
  const cameraButton = page.getByRole("button", {
    name: "Camera",
    exact: true,
  });
  await expect(cameraButton).toBeVisible({ timeout: 30_000 });

  const results: PhaseResult[] = [];
  results.push(await phase(page, "camera hidden, live", idle(page), false));
  await cameraButton.click();
  await expect(page.getByTestId("camera-panel-picture")).toHaveAttribute(
    "data-t-ns",
    /\d+/,
    { timeout: 30_000 },
  );
  results.push(await phase(page, "camera live", idle(page), true));
  results.push(
    await phase(page, "camera, pointer sweeping the plots", sweep(page), false),
  );

  const shownBytes = await recordFor("bench camera shown", RECORD_S);
  await cameraButton.click();
  await expect(page.getByTestId("camera-panel")).toHaveCount(0);
  const hiddenBytes = await recordFor("bench camera hidden", RECORD_S);

  // The recording made with the camera shown, played back and swept.
  await page.getByTestId("recordings").click();
  await page
    .getByTestId("recording")
    .filter({ hasText: "bench camera shown" })
    .getByRole("button", { name: /^Play back/ })
    .click();
  await expect(page.getByTestId("playback")).toContainText("Playing back");
  // Offered only when the recording holds pictures.
  await expect(cameraButton).toBeVisible({ timeout: 30_000 });
  await cameraButton.click();
  await expect(page.getByTestId("camera-panel-picture")).toHaveAttribute(
    "data-t-ns",
    /\d+/,
    { timeout: 30_000 },
  );
  results.push(
    await phase(page, "playback, pointer sweeping", sweep(page), false),
  );

  const workload = {
    camera: `${WIDTH}×${HEIGHT} clock camera, latency ${LATENCY_MS} ms`,
    recordSeconds: RECORD_S,
    viewport: "1600×1000 CSS px at 2×",
    browser: test.info().project.use.browserName ?? "webkit",
  };
  const sizes = {
    shownBytesPerMinute: Math.round((shownBytes / RECORD_S) * 60),
    hiddenBytesPerMinute: Math.round((hiddenBytes / RECORD_S) * 60),
  };
  mkdirSync("bench-results", { recursive: true });
  const file = `bench-results/video-${new Date().toISOString().replace(/[:.]/g, "-")}.json`;
  writeFileSync(file, JSON.stringify({ workload, results, sizes }, null, 2));

  const ms = (value: number | null) =>
    value === null ? "–" : value.toFixed(1);
  const mb = (bytes: number) => (bytes / 1e6).toFixed(1);
  console.log(
    [
      "",
      `Workload: ${JSON.stringify(workload)}`,
      "",
      "| phase | frame gap p50 / p95 (ms) | late frames | app work p50 / p95 (ms) | pictures/s | latency p50 / p95 (ms) | misread |",
      "|---|---|---|---|---|---|---|",
      ...results.map(
        (r) =>
          `| ${r.phase} | ${ms(r.intervalP50)} / ${ms(r.intervalP95)} | ${r.latePercent.toFixed(1)} % | ${ms(r.workP50)} / ${ms(r.workP95)} | ${r.picturesPerSecond.toFixed(1)} | ${ms(r.latencyP50)} / ${ms(r.latencyP95)} | ${r.misread} |`,
      ),
      "",
      `Recording, camera shown: ${mb(sizes.shownBytesPerMinute)} MB a minute`,
      `Recording, camera hidden: ${mb(sizes.hiddenBytesPerMinute)} MB a minute`,
      "",
      `Saved to ${file}`,
    ].join("\n"),
  );
});
