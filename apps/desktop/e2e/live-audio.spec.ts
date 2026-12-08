import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { addPanel, openRecording } from "./live-helpers";

/**
 * The Audio panel, through the engine of `playwright.live.config.ts`, on a recording
 * made fresh for the run by `e2e/fixtures/make_audio_recording.py` (ten seconds of a
 * 440 Hz tone at 16 kHz in 20 ms messages, silent from 4 s to 6 s; and `/voice`, Opus
 * packets in `foxglove.CompressedAudio`). Each test opens a copy of its own.
 */

function recording(name: string): string {
  process.env.DISRUPT_E2E_AUDIO_RECORDING ??= mkdtempSync(
    path.join(tmpdir(), "disrupt-e2e-audio-"),
  );
  const folder = process.env.DISRUPT_E2E_AUDIO_RECORDING;
  const made = path.join(folder, "audio.mcap");
  if (!existsSync(made)) {
    execFileSync(
      "uv",
      [
        "run",
        "--with",
        "mcap==1.6.0",
        "python",
        "-I",
        path.join(__dirname, "fixtures", "make_audio_recording.py"),
        made,
      ],
      { stdio: "inherit" },
    );
  }
  const copy = path.join(folder, `${name}.mcap`);
  if (!existsSync(copy)) copyFileSync(made, copy);
  return copy;
}

/** What the player measured since `__measureAudio` was set. */
interface Stats {
  scheduled: number;
  resynced: number;
  dropped: number;
  errors: number[];
  arrival: number[];
}

const stats = (page: Page) =>
  page.evaluate(
    () => (window as unknown as { __audioStats?: Stats }).__audioStats ?? null,
  );

/** How many of the waveform's pixels are drawn. */
const drawn = (page: Page) =>
  page.getByTestId("audio-wave").evaluate((canvas) => {
    const c = canvas as HTMLCanvasElement;
    const g = c.getContext("2d");
    if (!g) return 0;
    const pixels = g.getImageData(0, 0, c.width, c.height).data;
    let count = 0;
    for (let i = 3; i < pixels.length; i += 4) if (pixels[i] > 0) count++;
    return count;
  });

/** Opens a copy of the recording paused at its start, with an Audio panel on `topic`. */
async function openAudio(page: Page, name: string, topic = "/audio") {
  await openRecording(page, recording(name));
  const play = page.getByTestId("play");
  if ((await play.getAttribute("aria-label")) === "Pause") await play.click();
  await page.getByTestId("playback-track").focus();
  await page.keyboard.press("Home");
  await addPanel(page, "Audio");
  const field = page
    .getByTestId("audio-choose-topic")
    .or(page.getByTestId("path-start"))
    .getByTestId("path-field")
    .first();
  await field.fill(topic);
  await field.press("Enter");
  await expect(page.getByTestId("audio-panel")).toBeVisible();
}

test("an Audio panel plays a recording's sound in step with playback and draws it", async ({
  page,
}) => {
  await openAudio(page, "play");
  // The window lets sound start only from a click.
  await page.evaluate(() => {
    (window as unknown as { __measureAudio: boolean }).__measureAudio = true;
  });
  await page.getByTestId("audio-start").click();
  await expect(page.getByTestId("audio-mute")).toBeVisible();

  await page.getByTestId("play").click();
  await page.waitForTimeout(1_500);
  // A tone at half of full scale reaches the speakers: its RMS is 0.5 / √2.
  const level = () =>
    page.evaluate(
      () =>
        (
          window as unknown as { __audioPlayer?: { level(): number } }
        ).__audioPlayer?.level() ?? 0,
    );
  expect(await level()).toBeGreaterThan(0.3);
  await page.waitForTimeout(1_500);
  await page.getByTestId("play").click();
  // Paused, nothing more is heard once what was scheduled has played out.
  await expect.poll(level, { timeout: 2_000 }).toBeLessThan(0.01);

  await expect(page.getByTestId("audio-sound")).toHaveText(
    "16,000 Hz · 1 channel",
  );
  expect(await drawn(page)).toBeGreaterThan(200);
  const measured = await stats(page);
  if (!measured) throw new Error("nothing was measured");
  // Three seconds of 20 ms messages, nearly all heard, each where the moment says.
  expect(measured.scheduled).toBeGreaterThan(100);
  expect(measured.dropped).toBeLessThan(measured.scheduled / 10);
  const late = measured.errors.filter((e) => Math.abs(e) > 0.05);
  expect(late.length).toBeLessThan(measured.errors.length / 10);
  await page.screenshot({ path: "test-results/live-audio.png" });
});

test("an Audio panel mutes from its button and keeps that in its settings", async ({
  page,
}) => {
  await openAudio(page, "mute");
  await page.getByTestId("audio-start").click();
  const mute = page.getByTestId("audio-mute");
  await expect(mute).toHaveText("Mute");

  await mute.click();

  await expect(mute).toHaveText("Unmute");
  await expect(mute).toHaveAttribute("aria-pressed", "true");
  await page.getByTestId("panel-settings-open").click();
  await expect(page.getByRole("switch", { name: "Mute" })).toBeChecked();
});

test("an Audio panel draws the waveform before sound is turned on", async ({
  page,
}) => {
  // Before sound is turned on nothing plays, but the waveform still draws.
  await openAudio(page, "silent-start");
  await page.getByTestId("play").click();
  await expect.poll(() => drawn(page), { timeout: 10_000 }).toBeGreaterThan(0);
  await expect(page.getByTestId("audio-start")).toBeVisible();
});

test("an Audio panel decodes Opus in CompressedAudio and draws it", async ({
  page,
}) => {
  await openAudio(page, "opus", "/voice");
  await page.getByTestId("play").click();
  await expect.poll(() => drawn(page), { timeout: 10_000 }).toBeGreaterThan(0);
  const panel = page.getByTestId("audio-panel");
  await expect(panel).toContainText("48,000 Hz");
  await expect(panel).toContainText("2 channels");
  await expect(panel).not.toContainText("could not be played");
  await page.screenshot({ path: "test-results/audio-compressed.png" });
});
