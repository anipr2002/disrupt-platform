import { expect, test } from "@playwright/test";
import { sceneAt, treeRow } from "../e2e/helpers";
import { DataLink } from "../src/lib/datalink/client";

/**
 * The Scene page playing a moment past while Playwright's round trips to it are timed.
 * See `playwright.playback-stress.config.ts` for why and how to run it.
 *
 * `STRESS_PAGES` sets how many pages play at once (default 6), `STRESS_PLAY_S` how long
 * each plays (default 25), `STRESS_REPEAT` how many times each does it (default 2), and
 * `STRESS_BUSY` how many processes keep this computer's cores busy meanwhile (default
 * 6), as the full suite's other servers and pages do. With those, half the pages could
 * not be reached for 15 s while clouds of a moment past were asked for back to back;
 * paced to ten a second, the longest round trip was 0.4 s.
 */

const ENGINE = { url: "ws://127.0.0.1:4812", token: "stress" };
const PAGE = "/?port=4812&token=stress";
const MACHINE = "localhost:18141";
const PLAY_S = Number(process.env.STRESS_PLAY_S ?? 25);
/** One test per page, all at once: one worker each. */
const PAGES = [...Array(Number(process.env.STRESS_PAGES ?? 6)).keys()];
/** A round trip this long is a page the test can no longer reach. */
const STUCK_MS = 15_000;

test.describe.configure({ retries: 0 });

for (let round = 0; round < Number(process.env.STRESS_REPEAT ?? 2); round++) {
  for (const pageNo of PAGES) {
    test(`page ${pageNo} round ${round}: plays a moment past and stays reachable`, async ({
      page,
    }) => {
      const link = await DataLink.connect(ENGINE);
      try {
        const now = await link.machine();
        if (now.address !== MACHINE || now.state === "idle")
          await link.connectMachine(MACHINE).catch(() => {});
        await expect
          .poll(async () => (await link.machine()).state, { timeout: 60_000 })
          .toBe("connected");
      } finally {
        link.close();
      }
      await page.goto(`${PAGE}#/scene`);
      await expect(page.getByTestId("scene")).toBeVisible({ timeout: 60_000 });
      await expect(treeRow(page, "gripper1")).toBeVisible({ timeout: 60_000 });
      // Clouds arrived, counted in the page: each arrival writes when it was taken.
      await page.evaluate(() => {
        const w = window as unknown as { cloudsSeen: number };
        w.cloudsSeen = 0;
        new MutationObserver((changes) => {
          for (const change of changes) {
            if ((change.target as HTMLElement).dataset.camera) w.cloudsSeen++;
          }
        }).observe(document.body, {
          subtree: true,
          attributes: true,
          attributeFilter: ["data-t-ns"],
        });
      });
      await page.waitForTimeout(4000);
      await sceneAt(page, BigInt(Date.now() - 3000) * 1_000_000n);
      const play = page.getByTestId("scene-time-play");
      await play.click();
      await expect(play).toHaveAttribute("aria-pressed", "true");

      const seen = () =>
        page.evaluate(
          () => (window as unknown as { cloudsSeen: number }).cloudsSeen,
        );
      const firstSeen = await seen();
      const started = Date.now();
      const trips: number[] = [];
      let lastSeen = firstSeen;
      while (Date.now() - started < PLAY_S * 1000) {
        const asked = Date.now();
        const answer = await Promise.race([
          seen(),
          new Promise<null>((resolve) =>
            setTimeout(() => resolve(null), STUCK_MS),
          ),
        ]);
        trips.push(Date.now() - asked);
        if (answer === null) break;
        lastSeen = answer;
        await new Promise((resolve) => setTimeout(resolve, 200));
      }
      const playedS = (Date.now() - started) / 1000;
      const sorted = [...trips].sort((a, b) => a - b);
      const at = (q: number) =>
        sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))];
      const said = {
        cloudsPerS: Number(((lastSeen - firstSeen) / playedS).toFixed(1)),
        tripP50: at(0.5),
        tripP95: at(0.95),
        tripMax: sorted[sorted.length - 1],
        trips: trips.length,
      };
      console.log(`page ${pageNo} round ${round}: ${JSON.stringify(said)}`);
      expect(said.tripMax, "a round trip to the page").toBeLessThan(STUCK_MS);
      await play.click();
    });
  }
}
