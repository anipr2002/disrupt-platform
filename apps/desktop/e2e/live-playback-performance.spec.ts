import { expect, type Page, test } from "@playwright/test";
import { addPanel, openRecording, recording } from "./live-helpers";

/**
 * Playback Performance on the recording `e2e/fixtures/make_recording.py` writes, through
 * the engine of `playwright.live.config.ts`: a Map takes `/gps/fix`, ten fixes a second,
 * and the panel says how fast playback runs, the page's frame rate, what reaches the
 * panels, and how long a seek took.
 */

/** Pauses playback and puts the cursor at the start. */
async function pauseAtStart(page: Page) {
  const play = page.getByTestId("play");
  if ((await play.getAttribute("aria-label")) === "Pause") await play.click();
  await expect(page.getByTestId("playback-bar")).toHaveAttribute(
    "data-playing",
    "false",
  );
  await page.getByTestId("playback-track").focus();
  await page.keyboard.press("Home");
}

/** The number a reading of the panel starts with. */
async function reading(page: Page, key: string): Promise<number> {
  const text = await page.getByTestId(`performance-${key}`).textContent();
  return Number.parseFloat((text ?? "").replaceAll(",", ""));
}

test("Playback Performance says the speed played, the frame rate, the throughput by topic and the last seek", async ({
  page,
}) => {
  await openRecording(page, recording("performance"));
  await pauseAtStart(page);
  await addPanel(page, "map");
  await addPanel(page, "PlaybackPerformance");
  const panel = page.getByTestId("playback-performance");
  await expect(panel).toBeVisible();
  // Still, nothing moves and nothing arrives.
  await expect(page.getByTestId("performance-speed")).toHaveText("0.00×", {
    timeout: 5_000,
  });

  await page.getByTestId("play").click();
  // Played at 1×: a second of the recording a second, by the moment the page shows.
  await expect
    .poll(() => reading(page, "speed"), { timeout: 10_000 })
    .toBeGreaterThan(0.9);
  expect(await reading(page, "speed")).toBeLessThan(1.1);
  expect(await reading(page, "fps")).toBeGreaterThan(10);
  await expect(page.getByTestId("performance-fps")).toHaveText(/ fps$/);
  // At 1×, each frame shows about the time between frames.
  const perFrame = await reading(page, "data");
  expect(perFrame).toBeGreaterThan(1);
  expect(perFrame).toBeLessThan(150);
  // What reaches the panels: the Map's ten fixes a second.
  const fixes = page.locator(
    '[data-testid="performance-topic"][data-topic="/gps/fix"]',
  );
  await expect(fixes).toBeVisible({ timeout: 10_000 });
  await expect
    .poll(
      async () =>
        Number.parseFloat(
          (await fixes.locator("td").nth(2).textContent()) ?? "",
        ),
      { timeout: 10_000 },
    )
    .toBeGreaterThanOrEqual(8);
  expect(await reading(page, "messages")).toBeGreaterThanOrEqual(8);
  await expect(page.getByTestId("performance-throughput")).toHaveText(
    /^\d+\.\d\d Mbps$/,
  );

  // A seek is timed until the first messages after it reach the panels: the one to
  // the start before playing, and another now.
  const seek = page.getByTestId("performance-seek");
  await expect(seek).toHaveText(/^\d+\.\d ms$/);
  const before = await seek.textContent();
  await page.getByTestId("playback-track").focus();
  await page.keyboard.press("Home");
  await expect(seek).not.toHaveText(before ?? "", { timeout: 10_000 });
  await expect(seek).toHaveText(/^\d+\.\d ms$/);
  await page.screenshot({ path: "test-results/playback-performance.png" });
});
