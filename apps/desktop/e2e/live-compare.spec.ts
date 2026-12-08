import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { addPanel, openRecording } from "./live-helpers";

/**
 * Two recordings compared, through the engine of `playwright.live.config.ts`: two runs
 * of one robot driving along x at a metre a second, written fresh for the run by
 * `e2e/fixtures/make_compare_recording.py`, the second 1.5 s ahead of the first. Lined
 * up by the event each carries where the robot has driven 2 m, the second is slid
 * +1.500 s, and Plot, State Transitions, Map and 3D then read the same from both.
 */

/** A run written with a lead of `leadMs`, under a name of the test's own. */
function run(name: string, leadMs: number): string {
  process.env.DISRUPT_E2E_COMPARE_RECORDING ??= mkdtempSync(
    path.join(tmpdir(), "disrupt-e2e-compare-"),
  );
  const made = path.join(
    process.env.DISRUPT_E2E_COMPARE_RECORDING,
    `${name}.mcap`,
  );
  if (!existsSync(made))
    execFileSync(
      "uv",
      [
        "run",
        "--with",
        "mcap==1.6.0",
        "python",
        "-I",
        path.join(__dirname, "fixtures", "make_compare_recording.py"),
        made,
        String(leadMs),
      ],
      { stdio: "inherit" },
    );
  return made;
}

/** Each drawn section's first group's place, by topic, from a 3D panel's answer. */
type Places = Map<string, number[]>;

/**
 * A 3D panel's answer, as the data link frames a processor's binary answer (`DPA1`, its
 * id and epoch) around the `D3D2` layout `crates/live/src/processor/three_d.rs` gives:
 * the place in the fixed frame of each section's first group.
 */
function readThreeD(frame: Buffer): Places | null {
  if (frame.length < 28) return null;
  if (frame.subarray(0, 4).toString() !== "DPA1") return null;
  const body = frame.subarray(16);
  if (body.subarray(0, 4).toString() !== "D3D2") return null;
  const length = body.readUInt32LE(4);
  const head = JSON.parse(body.subarray(8, 8 + length).toString()) as {
    sections: { topic: string; groups: number }[];
  };
  let at = (8 + length + 3) & ~3;
  at += 4 + body.readUInt32LE(at) * 28;
  at += 4;
  const places: Places = new Map();
  for (const section of head.sections) {
    if (section.groups > 0)
      places.set(
        section.topic,
        Array.from({ length: 7 }, (_, i) => body.readFloatLE(at + i * 4)),
      );
    at += section.groups * 28;
  }
  return places;
}

async function playbackMs(page: Page): Promise<number> {
  return Number(await page.getByTestId("playback-time").textContent()) * 1000;
}

/** Steps the playhead to `ms` half a second a press, waiting for each to land. */
async function stepTo(page: Page, ms: number) {
  await page.getByTestId("playback-track").focus();
  for (;;) {
    const at = Math.round(await playbackMs(page));
    if (at >= ms) return;
    await page.keyboard.press("Alt+ArrowRight");
    await expect
      .poll(async () => Math.round(await playbackMs(page)))
      .toBe(Math.min(ms, at + 500));
  }
}

/** Adds a panel of `type` and gives its first message path. */
async function addWithPath(page: Page, type: string, value: string) {
  await addPanel(page, type);
  const start = page.getByTestId("path-start").getByTestId("path-field");
  await start.fill(value);
  await start.press("Enter");
  await expect(page.getByTestId("path-start")).toHaveCount(0);
}

test("two recordings compared, one slid 1.5 s by their events, line up in Plot, State Transitions, Map and 3D", async ({
  page,
}) => {
  const first = run("compare-panels-a", 0);
  const second = run("compare-panels-b", 1_500);
  // The 3D panel's latest answer, read off the data link.
  const seen: { places: Places | null } = { places: null };
  page.on("websocket", (socket) =>
    socket.on("framereceived", ({ payload }) => {
      if (typeof payload === "string") return;
      seen.places = readThreeD(payload) ?? seen.places;
    }),
  );
  const x = (topic: string) => seen.places?.get(topic)?.[0];

  await openRecording(page, first);
  const play = page.getByTestId("play");
  if ((await play.getAttribute("aria-label")) === "Pause") await play.click();
  await page.getByTestId("compare").click();
  await page.getByTestId("compare-paths").fill(second);
  await page.getByTestId("compare-open").click();
  await expect(page.getByTestId("compare")).toHaveAttribute(
    "data-compared",
    "B",
  );
  await expect(page.getByTestId("compare-offset")).toHaveText("+0.000 s");

  await addPanel(page, "3D");
  await addPanel(page, "map");
  await addWithPath(page, "Plot", "/value.metres");
  await addWithPath(page, "StateTransitions", "/step.step");
  await stepTo(page, 6_000);

  // Started together, the second is 1.5 m further on in 3D.
  const apart = () => {
    const a = x("/scan");
    const b = x("//B/scan");
    return a === undefined || b === undefined
      ? null
      : Math.round((b - a) * 1000) / 1000;
  };
  await expect.poll(apart, { timeout: 15_000 }).toBe(1.5);
  expect(x("/scan")).toBeCloseTo(6, 3);

  // Lined up by the event each carries: slid 1.5 s, the same place in both.
  await page.getByTestId("compare").click();
  await expect(page.getByTestId("compare-event-a")).toContainText("go");
  await expect(page.getByTestId("compare-event-b")).toContainText("go");
  await page.getByTestId("compare-align-events").click();
  await expect(page.getByTestId("compare-offset")).toHaveText("+1.500 s", {
    timeout: 10_000,
  });
  await page.keyboard.press("Escape");
  await expect.poll(apart, { timeout: 15_000 }).toBe(0);
  expect(x("//B/scan")).toBeCloseTo(6, 3);
  await page.getByRole("tab", { name: /scan/ }).click();
  await page.screenshot({ path: "test-results/compare-panels.png" });

  // Map: the second's fix under the first's, labelled, at the same place.
  const fix = (topic: string, part: string) =>
    page
      .locator(`[data-testid="map-topic"][data-topic="${topic}"]`)
      .locator(`[data-part="${part}"]`);
  await expect(
    page.locator('[data-testid="map-topic"]').getByTestId("map-slot"),
  ).toHaveText(["A", "B"]);
  await expect(fix("//B/gps/fix", "lat")).toHaveText(/\d/);
  await expect
    .poll(async () => fix("//B/gps/fix", "lat").textContent())
    .toBe(await fix("/gps/fix", "lat").textContent());

  // Plot: the same path read from both, the same under the pointer.
  await page.getByRole("tab", { name: /metres/ }).click();
  await expect(page.getByTestId("plot-slot")).toHaveText(["A", "B"]);
  const body = page.getByTestId("plot-body");
  const plotBox = await body.boundingBox();
  if (!plotBox) throw new Error("the plot is not on screen");
  await page.mouse.move(
    plotBox.x + plotBox.width * 0.4,
    plotBox.y + plotBox.height / 2,
  );
  const readout = (p: string) =>
    page.locator(`[data-testid="plot-readout"][data-path="${p}"]`);
  await expect(readout("//B/value.metres")).toHaveText(/\d/, {
    timeout: 15_000,
  });
  await expect
    .poll(async () => readout("//B/value.metres").textContent(), {
      timeout: 15_000,
    })
    .toBe(await readout("/value.metres").textContent());

  // State Transitions: a lane from each, the second's under the first's, in the same
  // state from the same moment.
  await page.getByRole("tab", { name: /step/ }).click();
  const lanes = page.getByTestId("state-transitions").locator("canvas");
  const latest = async () =>
    ((await lanes.getAttribute("data-latest")) ?? "").split(" ");
  await expect.poll(async () => (await latest()).length).toBe(2);
  const [inA, inB] = await latest();
  expect(inA).toMatch(/^A:6@\d+$/);
  expect(inB).toBe(inA.replace("A:", "B:"));
});
