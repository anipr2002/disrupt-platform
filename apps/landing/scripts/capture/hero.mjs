/**
 * The hero's video: the real app playing a recording once round, filmed off the screen
 * at the rate the browser paints, then made a video that loops where the recording does.
 *
 *   node apps/landing/scripts/capture/hero.mjs <recording.mcap>
 *
 * The recording is opened with a dashboard laid out for it (3D beside the three front
 * cameras over a plot of where the car is), the timeline out, played once round to warm what the
 * panels keep, then from its start again while filmed. Writes `hero.mp4`, `hero-sm.mp4`
 * and `hero.webp` (its first frame) into `public/app/`. Needs ffmpeg.
 */

import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  arrange,
  chrome,
  launch,
  openFiles,
  out,
  panel,
  park,
  split,
  testid,
} from "./app.mjs";

const [recording] = process.argv.slice(2);
/** The first second has no keyframe yet: the video starts after it. */
const FROM_S = Number(process.env.HERO_FROM_S ?? "1.2");
/**
 * Where the page loops the film from once a range is chosen (`filmAt(RANGE.from)` in
 * `src/lib/film.ts`, at or just before it): a keyframe there makes the jump back
 * cheap, where the next keyframe before it would be eight seconds of decoding.
 */
const LOOP_FROM_S = "4.7";
if (!recording) {
  console.error("usage: hero.mjs <recording.mcap>");
  process.exit(2);
}

const BASE = 'tf{child_frame_id=="base_link"}.translation';
await arrange(
  recording,
  "Drive",
  split(
    "row",
    [
      panel("3d", "3D", {
        cameraState: {
          distance: 44,
          perspective: true,
          phi: 50,
          target: [0, 0, 0],
          targetOffset: [0, 0, 0],
          targetOrientation: [0, 0, 0, 1],
          thetaOffset: -24,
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
      }),
      split(
        "column",
        [
          split(
            "row",
            ["left", "center", "right"].map((side) =>
              panel(`image-${side}`, "Image", {
                imageMode: {
                  imageTopic: `/camera/ring_front_${side}/compressed_image_downsampled`,
                },
                smooth: true,
              }),
            ),
          ),
          panel("plot", "Plot", {
            paths: [
              { value: `${BASE}.x`, enabled: true, label: "x in map (m)" },
            ],
            showLegend: true,
            legendDisplay: "floating",
            showXAxisLabels: true,
            showYAxisLabels: true,
            isSynced: true,
            xAxisVal: "timestamp",
          }),
        ],
        [0.56, 0.44],
      ),
    ],
    [0.56, 0.44],
  ),
);

const { browser, context, page } = await launch();
await openFiles(page, [recording]);
await testid(page, "dashboard-panel").first().waitFor();
await chrome(page, { timeline: true });

const bar = testid(page, "playback-bar");
const button = (name) => bar.getByRole("button", { name, exact: true });
const loop = button("Loop");
if ((await loop.getAttribute("aria-pressed")) !== "true") await loop.click();
if (await button("Pause").count()) await button("Pause").click();
await park(page);
await page.keyboard.press("Home");
const text = await bar.innerText();
const length = Number(/\/\s*([\d.]+)\s*s/.exec(text)?.[1] ?? "NaN");
console.log(`recording is ${length} s`);

// Once round to warm the panels: decoders, filmstrips, the plot's history.
await page.keyboard.press("Space");
await page.waitForTimeout(length * 1000 + 500);
await page.keyboard.press("Space");
await page.keyboard.press("Home");
await page.waitForTimeout(2500);

const frames = mkdtempSync(join(tmpdir(), "hero-"));
const shots = [];
const cdp = await context.newCDPSession(page);
cdp.on("Page.screencastFrame", async (event) => {
  shots.push({ at: event.metadata.timestamp, data: event.data });
  await cdp.send("Page.screencastFrameAck", { sessionId: event.sessionId });
});
await cdp.send("Page.startScreencast", {
  format: "jpeg",
  quality: 95,
  maxWidth: 2880,
  maxHeight: 1800,
  everyNthFrame: 1,
});
await page.waitForTimeout(400);
const played = Date.now() / 1000;
await page.keyboard.press("Space");
await page.waitForTimeout(length * 1000 + 400);
await cdp.send("Page.stopScreencast");
await page.keyboard.press("Space");
await browser.close();

// From FROM_S after Play to once round: the last frame before then is where it starts.
const from = played + FROM_S;
const before = shots.filter((s) => s.at <= from).at(-1);
const kept = [
  ...(before ? [{ ...before, at: from }] : []),
  ...shots.filter((s) => s.at > from && s.at < played + length),
];
console.log(
  `${shots.length} frames, ${kept.length} kept: ${(kept.length / (length - FROM_S)).toFixed(1)} a second`,
);
const list = [];
kept.forEach((shot, i) => {
  const file = join(frames, `${String(i).padStart(5, "0")}.jpg`);
  writeFileSync(file, Buffer.from(shot.data, "base64"));
  const until = kept[i + 1]?.at ?? played + length;
  list.push(`file '${file}'`, `duration ${(until - shot.at).toFixed(4)}`);
});
list.push(
  `file '${join(frames, `${String(kept.length - 1).padStart(5, "0")}.jpg`)}'`,
);
writeFileSync(join(frames, "list.txt"), list.join("\n"));

mkdirSync(out, { recursive: true });
const encode = (width, crf, name) =>
  execFileSync(
    "ffmpeg",
    [
      "-y",
      "-loglevel",
      "error",
      "-f",
      "concat",
      "-safe",
      "0",
      "-i",
      join(frames, "list.txt"),
      "-vf",
      `scale=${width}:-2:flags=lanczos,fps=30`,
      "-c:v",
      "libx264",
      "-preset",
      "slow",
      "-tune",
      "animation",
      "-crf",
      String(crf),
      "-force_key_frames",
      `0,${LOOP_FROM_S}`,
      "-pix_fmt",
      "yuv420p",
      "-movflags",
      "+faststart",
      "-an",
      join(out, name),
    ],
    { stdio: "inherit" },
  );
encode(1920, 23, "hero.mp4");
encode(1200, 24, "hero-sm.mp4");
execFileSync("ffmpeg", [
  "-y",
  "-loglevel",
  "error",
  "-i",
  join(frames, "00000.jpg"),
  "-vf",
  "scale=1920:-2:flags=lanczos",
  "-quality",
  "88",
  join(out, "hero.webp"),
]);
rmSync(frames, { recursive: true });
console.log(`written to ${out}`);
