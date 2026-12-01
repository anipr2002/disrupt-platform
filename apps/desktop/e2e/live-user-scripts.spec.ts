import { expect, type Page, test } from "@playwright/test";
import { addPanel, openRecording, recording } from "./live-helpers";

/**
 * User scripts on a recording, through the engine of `playwright.live.config.ts` and
 * the recording `e2e/fixtures/make_recording.py` writes (`/demo/sine` is
 * sin(2πt/4) at 50 Hz): a script written in the User Scripts panel, compiled and run in
 * the window, whose output topic a Plot shows like any other.
 */

const DOUBLED = `import { Input } from "./types";

type Output = { data: number };

export const inputs = ["/demo/sine"];
export const output = "/studio_script/doubled";

export default function script(event: Input<"/demo/sine">): Output {
  log(event.message.data);
  return { data: event.message.data * 2 };
}
`;

/** Writes `code` into the panel's editor in place of what it holds. */
async function write(page: Page, code: string) {
  await page.locator(".cm-content").click();
  await page.keyboard.press("Meta+A");
  await page.keyboard.insertText(code);
}

/** A new script in a new User Scripts panel, holding `code`, saved. */
async function newScript(page: Page, code: string) {
  await addPanel(page, "NodePlayground");
  await page.getByRole("button", { name: "New script" }).last().click();
  await expect(page.getByTestId("script-editor")).toBeVisible();
  await write(page, code);
  await page.keyboard.press("Meta+S");
}

const DOUBLED_PATH = "/studio_script/doubled.data";
const SINE_PATH = "/demo/sine.data";
/** The most twice the sine moves from one of its messages to the next, at 50 Hz. */
const ONE_MESSAGE = 0.065;

/** Plays the recording until past `seconds`, then pauses it. */
async function playUntil(page: Page, seconds: number) {
  await page.getByTestId("play").click();
  await expect
    .poll(async () =>
      Number(await page.getByTestId("playback-time").textContent()),
    )
    .toBeGreaterThan(seconds);
  await page.getByTestId("play").click();
}

/** What a Plot's legend reads for `path` at the moment shown. */
async function reads(page: Page, path: string): Promise<number> {
  const text = await page
    .locator(`[data-testid="plot-readout"][data-path="${path}"]`)
    .textContent();
  return Number(text?.replace("−", "-") || Number.NaN);
}

test("a script doubling /demo/sine.data is plotted as the recording plays, and again after a seek", async ({
  page,
}) => {
  await openRecording(page, recording("user-scripts"));
  await newScript(page, DOUBLED);
  await expect(page.getByTestId("script-status")).toHaveText("Running", {
    timeout: 30_000,
  });
  // Its output is a topic of the source, listed with the recording's own.
  await expect(
    page.locator(
      '[data-testid="topic-row"][data-topic="/studio_script/doubled"]',
    ),
  ).toBeVisible();

  // A Plot of its output beside a Plot of its input, each reading at the moment shown.
  for (const path of [DOUBLED_PATH, SINE_PATH]) {
    await addPanel(page, "Plot");
    await page.getByTestId("path-step").filter({ hasText: path }).click();
    await page
      .getByRole("button", { name: `Settings of Plot · ${path}` })
      .click();
    await page
      .getByRole("switch", { name: "Values at the moment shown" })
      .click();
    await page.keyboard.press("Escape");
  }
  /**
   * How far the output is from twice the input at the moment shown. Paused, the player
   * may have handed on messages only up to one before the moment it shows, while the
   * input's Plot is read whole, so the output may trail by one message: at 50 Hz, twice
   * the sine moves at most 2π/4 × 0.02 × 2 = 0.063 between two.
   */
  const off = async () =>
    Math.abs(
      (await reads(page, DOUBLED_PATH)) - 2 * (await reads(page, SINE_PATH)),
    );

  // Played a while from the start, it reads twice the sine at the moment shown.
  await playUntil(page, 0.4);
  await expect.poll(off).toBeLessThan(ONE_MESSAGE);
  // Twice, not once: the sine is above 0.58 between 0.4 s and 1.6 s.
  expect(Math.abs(await reads(page, DOUBLED_PATH))).toBeGreaterThan(1.1);
  await page.screenshot({ path: "test-results/live-user-scripts-plot.png" });

  // Sought back to the start, the script starts over and the plot is read again.
  await page.getByTestId("playback-track").focus();
  await page.keyboard.press("Home");
  await playUntil(page, 0.4);
  await expect.poll(off).toBeLessThan(ONE_MESSAGE);
  // Twice, not once: the sine is above 0.58 between 0.4 s and 1.6 s.
  expect(Math.abs(await reads(page, DOUBLED_PATH))).toBeGreaterThan(1.1);

  // What it logged is in the panel.
  await page.getByRole("tab", { name: /Logs/ }).click();
  await expect(
    page.getByTestId("script-logs").locator("li").first(),
  ).toHaveText(/^-?\d/);
});

test("a type error is shown with its line and column, and the script does not run", async ({
  page,
}) => {
  await openRecording(page, recording("user-scripts-error"));
  await newScript(
    page,
    DOUBLED.replace("event.message.data * 2", "event.message.nope"),
  );

  const problem = page.getByTestId("script-problems").locator("li").first();
  await expect(problem).toContainText("10:32", { timeout: 30_000 });
  await expect(problem).toContainText("Property 'nope' does not exist");
  await expect(page.getByTestId("script-status")).toHaveText("Not running");
  await page.screenshot({ path: "test-results/live-user-scripts-error.png" });
});

test("scripts are renamed and deleted from the list", async ({ page }) => {
  await openRecording(page, recording("user-scripts-list"));
  await newScript(page, DOUBLED);
  await page.getByRole("button", { name: "New script" }).first().click();
  const rows = page.getByTestId("script-row");
  await expect(rows).toHaveText(["Untitled", "Untitled 2"]);

  await rows.first().dblclick();
  const name = page.getByRole("textbox", { name: "Script name" });
  await name.fill("Doubled");
  await name.press("Enter");
  await expect(rows).toHaveText(["Doubled", "Untitled 2"]);

  await rows.nth(1).hover();
  await page.getByRole("button", { name: "More for Untitled 2" }).click();
  await page.getByRole("menuitem", { name: "Delete" }).click();
  await expect(rows).toHaveText(["Doubled"]);
});
