/**
 * Whether the topic list's rates starve video on the same bridge:
 * `playwright.rates-bench.config.ts` says how to run it.
 *
 * Connects to the bridge again and again with the topic list open (or closed, to
 * compare) and an Image panel on 30 fps H.264, and for each connection counts, in the
 * page: the frames given to the panel's player, decoded and drawn a second, over a few
 * seconds after the first picture, and the fewest given in any one of those seconds;
 * and every error WebCodecs' decoder reported, which on a stream missing frames is a
 * delta frame decoded without what it refers to. Also the rate the engine took the
 * video at, from the list's row, how many topics the list showed a rate for, and, when
 * the bridge runs in a container this computer's Docker reaches, what the container
 * sent a second while counting and while nothing was connected, and what the video's
 * publisher says it sent: its log's running count of frames, written every 5 s, read
 * with the time it was written. A starved publisher sends fewer frames whatever the
 * list does, so what reaches the panel is judged against what was published. Results
 * are printed and saved under `bench-results/topic-rates-<open|closed>.json`.
 */

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { expect, type Page, test } from "@playwright/test";

const PAGE = "/?port=4847&token=rates";
const BRIDGE =
  process.env.BENCH_RATES_BRIDGE ?? "ws://disrupt-ros-jazzy-1.orb.local:8790";
const TOPIC = process.env.BENCH_RATES_TOPIC ?? "/video/h264";
const CONNECTS = Number(process.env.BENCH_RATES_CONNECTS ?? 30);
const SECONDS = Number(process.env.BENCH_RATES_SECONDS ?? 6);
const LIST = process.env.BENCH_RATES_LIST === "closed" ? "closed" : "open";
/** The bridge's container, whose network interface's bytes sent are read. */
const CONTAINER =
  process.env.BENCH_RATES_CONTAINER ??
  (process.env.BENCH_RATES_BRIDGE ? "" : "disrupt-ros-jazzy-1");
/** The publisher's log in that container, whose last line is `h264: <n> frames sent, …`. */
const PUBLISHER_LOG =
  process.env.BENCH_RATES_PUBLISHER_LOG ??
  (CONTAINER ? "/tmp/video/h264.log" : "");

interface Counts {
  received: number;
  decoded: number;
  drawn: number;
}

/** One connection's figures. */
interface Connect {
  firstPictureMs: number;
  receivedPerS: number;
  /** The fewest frames given to the player in any one second counted. */
  worstSecond: number;
  decodedPerS: number;
  drawnPerS: number;
  decoderErrors: string[];
  /** The rate the list shows for the video, as the engine took it. */
  engineRate: string | null;
  /** How many of the list's rows showed a rate in Hz. */
  rated: number;
  /** MB a second the bridge's container sent while counting, or null when not read. */
  sentMBps: number | null;
  /** And in the seconds after disconnecting. */
  idleMBps: number | null;
  /** Frames a second the publisher says it sent, about while counting, or null. */
  publishedPerS: number | null;
}

/** What the panel's player has counted so far, or null before it exists. */
const counts = (page: Page) =>
  page.evaluate(() => {
    const canvas = document.querySelector('[data-testid="image-canvas"]') as
      | (HTMLCanvasElement & { __video?: { counts: Counts } })
      | null;
    const c = canvas?.__video?.counts;
    return c
      ? { received: c.received, decoded: c.decoded, drawn: c.drawn }
      : null;
  });

/** Bytes the bridge's container has sent on its network, or null when not read. */
function sent(): number | null {
  if (!CONTAINER) return null;
  const dev = execFileSync("docker", [
    "exec",
    CONTAINER,
    "cat",
    "/proc/net/dev",
  ]).toString();
  const line = dev.split("\n").find((l) => l.trim().startsWith("eth0:"));
  return line ? Number(line.split(":")[1].trim().split(/\s+/)[8]) : null;
}

/** The publisher's running count of frames sent and when it was written, or null. */
function published(): { frames: number; atS: number } | null {
  if (!CONTAINER || !PUBLISHER_LOG) return null;
  const [at, line] = execFileSync("docker", [
    "exec",
    CONTAINER,
    "sh",
    "-c",
    `stat -c %.9Y ${PUBLISHER_LOG}; tail -n 1 ${PUBLISHER_LOG}`,
  ])
    .toString()
    .split("\n");
  const frames = line?.match(/(\d+) frames sent/)?.[1];
  return frames ? { frames: Number(frames), atS: Number(at) } : null;
}

/** Frames a second between two of the publisher's counts, or null when no new count came. */
function publishedPerSecond(
  from: ReturnType<typeof published>,
  to: ReturnType<typeof published>,
): number | null {
  if (!from || !to || to.atS <= from.atS) return null;
  return (to.frames - from.frames) / (to.atS - from.atS);
}

const perSecond = (from: number | null, to: number | null, s: number) =>
  from === null || to === null ? null : (to - from) / s / 1e6;

async function connect(page: Page) {
  await page.goto(PAGE);
  await page.getByTestId("connect-bridge").click();
  await page.getByTestId("bridge-address").fill(BRIDGE);
  await page.getByTestId("bridge-connect").click();
  await expect(page.getByTestId("live")).toHaveAttribute(
    "data-state",
    "connected",
    { timeout: 20_000 },
  );
}

const median = (values: number[]) => {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.floor(sorted.length / 2)] ?? 0;
};

test(`video beside the topic list (${LIST}): frames a second and decoder errors over ${CONNECTS} connects`, async ({
  page,
}) => {
  // Every error the page's decoders report, kept per page load.
  await page.addInitScript(() => {
    const errors: string[] = [];
    (window as unknown as { __decodeErrors: string[] }).__decodeErrors = errors;
    const Real = window.VideoDecoder;
    if (!Real) return;
    window.VideoDecoder = class extends Real {
      constructor(init: VideoDecoderInit) {
        super({
          ...init,
          error: (error) => {
            errors.push(error.message);
            init.error(error);
          },
        });
      }
    };
  });

  const results: Connect[] = [];
  for (let i = 0; i < CONNECTS; i++) {
    await connect(page);
    // The engine keeps the bridge's dashboard, so the panel added on the first
    // connection is there on every later one, once the dashboard is read.
    if (i === 0) {
      await page.getByTestId("add-panel").click();
      await page
        .getByTestId("panel-menu")
        .locator('[data-testid="panel-menu-item"][data-type="Image"]')
        .click();
      const field = page.getByTestId("path-start").getByTestId("path-field");
      await field.fill(TOPIC);
      await field.press("Enter");
    }
    await expect(page.getByTestId("image-panel")).toHaveCount(1, {
      timeout: 10_000,
    });
    const toggle = page.getByRole("button", {
      name: /^(Show|Hide) topics$/,
    });
    if (
      (await toggle.getAttribute("aria-expanded")) !== String(LIST === "open")
    )
      await toggle.click();

    const started = Date.now();
    await expect
      .poll(async () => (await counts(page))?.drawn ?? 0, {
        timeout: 20_000,
        intervals: [50],
      })
      .toBeGreaterThan(0);
    const firstPictureMs = Date.now() - started;
    // Past the first GOP, so the count is of the stream as it runs.
    await page.waitForTimeout(1_000);
    const from = (await counts(page)) as Counts;
    const fromAt = Date.now();
    const sentFrom = sent();
    const publishedFrom = published();
    let worstSecond = Number.POSITIVE_INFINITY;
    let last = from;
    for (let second = 0; second < SECONDS; second++) {
      await page.waitForTimeout(1_000);
      const now = (await counts(page)) as Counts;
      worstSecond = Math.min(worstSecond, now.received - last.received);
      last = now;
    }
    const to = last;
    const s = (Date.now() - fromAt) / 1_000;
    const sentMBps = perSecond(sentFrom, sent(), s);
    // The publisher writes its count every 5 s: wait for the next one past the window.
    let publishedTo = published();
    for (
      let wait = 0;
      wait < 6 && publishedTo?.atS === publishedFrom?.atS;
      wait++
    ) {
      await page.waitForTimeout(1_000);
      publishedTo = published();
    }
    const publishedPerS = publishedPerSecond(publishedFrom, publishedTo);

    const rates = page.getByTestId("topic-rate");
    const shown = LIST === "open" ? await rates.allTextContents() : [];
    const engineRate =
      LIST === "open"
        ? await page
            .locator(`[data-testid="topic-row"][data-topic="${TOPIC}"]`)
            .getByTestId("topic-rate")
            .textContent()
        : null;
    const decoderErrors = await page.evaluate(
      () => (window as unknown as { __decodeErrors: string[] }).__decodeErrors,
    );
    await page.getByTestId("source-close").click();
    await expect(page.getByTestId("live")).toHaveCount(0);
    // What the container sends with nothing of this run connected: other clients.
    await page.waitForTimeout(500);
    const idleFrom = sent();
    await page.waitForTimeout(2_000);
    const idleMBps = perSecond(idleFrom, sent(), 2);

    const result: Connect = {
      firstPictureMs,
      receivedPerS: (to.received - from.received) / s,
      worstSecond,
      decodedPerS: (to.decoded - from.decoded) / s,
      drawnPerS: (to.drawn - from.drawn) / s,
      decoderErrors,
      engineRate,
      rated: shown.filter((text) => text.endsWith("Hz")).length,
      sentMBps,
      idleMBps,
      publishedPerS,
    };
    results.push(result);
    console.log(
      `connect ${i + 1}: first picture ${firstPictureMs} ms, ${result.receivedPerS.toFixed(1)} received/s (worst second ${worstSecond}), ${result.drawnPerS.toFixed(1)} drawn/s, engine ${engineRate ?? "-"}, ${result.rated} rated, ${decoderErrors.length} decoder errors, sent ${sentMBps?.toFixed(2) ?? "-"} MB/s (idle ${idleMBps?.toFixed(2) ?? "-"}), published ${publishedPerS?.toFixed(1) ?? "-"}/s`,
    );
  }

  const summary = {
    bridge: BRIDGE,
    topic: TOPIC,
    list: LIST,
    connects: results.length,
    seconds: SECONDS,
    busyCores: Number(process.env.STRESS_BUSY ?? 0),
    medianReceivedPerS: median(results.map((r) => r.receivedPerS)),
    minReceivedPerS: Math.min(...results.map((r) => r.receivedPerS)),
    worstSecond: Math.min(...results.map((r) => r.worstSecond)),
    connectsWithASecondUnder25: results.filter((r) => r.worstSecond < 25)
      .length,
    medianDrawnPerS: median(results.map((r) => r.drawnPerS)),
    minDrawnPerS: Math.min(...results.map((r) => r.drawnPerS)),
    medianFirstPictureMs: median(results.map((r) => r.firstPictureMs)),
    connectsWithDecoderErrors: results.filter((r) => r.decoderErrors.length > 0)
      .length,
    decoderErrors: results.flatMap((r) => r.decoderErrors),
    medianRated: median(results.map((r) => r.rated)),
    medianSentMBps: CONTAINER
      ? median(results.map((r) => r.sentMBps ?? 0))
      : null,
    medianPublishedPerS: median(
      results.flatMap((r) =>
        r.publishedPerS === null ? [] : [r.publishedPerS],
      ),
    ),
    /** Frames given to the panel against frames published, connection by connection. */
    medianDelivered: median(
      results.flatMap((r) =>
        r.publishedPerS ? [r.receivedPerS / r.publishedPerS] : [],
      ),
    ),
    connectsDeliveringUnder90Percent: results.filter(
      (r) => r.publishedPerS && r.receivedPerS / r.publishedPerS < 0.9,
    ).length,
    medianIdleMBps: CONTAINER
      ? median(results.map((r) => r.idleMBps ?? 0))
      : null,
    results,
  };
  console.log(JSON.stringify({ ...summary, results: undefined }, null, 2));
  mkdirSync("bench-results", { recursive: true });
  writeFileSync(
    `bench-results/topic-rates-${LIST}.json`,
    JSON.stringify(summary, null, 2),
  );
});
