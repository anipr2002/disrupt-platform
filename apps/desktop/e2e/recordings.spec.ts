import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { frameCount, signalOption } from "./helpers";

/**
 * Recording a real viam-server with fake components (`e2e/fixtures/`) and playing it
 * back, through an engine these tests have to themselves that records into a fresh
 * folder. The connection belongs to the engine, so the tests take turns.
 */

const MACHINE = "localhost:18080";
const ENGINE = { url: "ws://127.0.0.1:4784", token: "recordings" };

test.describe.configure({ mode: "serial" });

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

test.beforeEach(async ({ page }) => {
  await engine(async (link) => {
    await link.endRecording();
    await link.disconnectMachine();
  });
  await page.goto("/?port=4784&token=recordings#/timeline");
  await page.evaluate(() => localStorage.clear());
  await page.reload();
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
});

test.afterAll(async () => {
  await engine(async (link) => {
    await link.endRecording();
    await link.disconnectMachine();
  });
});

/** The sidebar's way to the recordings, which also says whether one is going. */
const recordingsButton = (page: Page) => page.getByTestId("recordings");
const recordingsHeading = (page: Page) =>
  page.getByRole("heading", { name: "Recordings", level: 1 });
const machineButton = (page: Page) => page.getByTestId("machine");

async function connect(page: Page) {
  await machineButton(page).click();
  await page.getByLabel("Machine address").fill(MACHINE);
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");
  await page.keyboard.press("Escape");
  // Recording starts on the engine's next tick after it connects.
  await expect(recordingsButton(page)).toHaveAttribute(
    "data-recording",
    "auto",
  );
}

/** Goes to the recordings, unless they are already shown. */
async function openRecordings(page: Page) {
  if ((await recordingsButton(page).getAttribute("aria-current")) !== "page") {
    await recordingsButton(page).click();
  }
  await expect(recordingsHeading(page)).toBeVisible();
}

/** Records by hand for a moment, under `name`, and ends it. */
async function recordFor(page: Page, name: string) {
  await openRecordings(page);
  await page.getByLabel("Name of the recording").fill(name);
  await page.getByRole("button", { name: "Record", exact: true }).click();
  await expect(recordingsButton(page)).toHaveAttribute(
    "data-recording",
    "named",
  );
  // Long enough for several readings of every component to be written.
  await page.waitForTimeout(1500);
  await openRecordings(page);
  await page.getByRole("button", { name: "End recording" }).click();
  await expect(recordingsButton(page)).not.toHaveAttribute(
    "data-recording",
    "named",
  );
}

test("says a machine is being recorded once it is connected", async ({
  page,
}) => {
  await expect(recordingsButton(page)).toHaveAttribute(
    "data-recording",
    "none",
  );

  await connect(page);
  await openRecordings(page);

  await expect(
    page.getByText(`Everything from ${MACHINE} is being recorded.`, {
      exact: false,
    }),
  ).toBeVisible();
});

test("counts how long a recording by hand has run", async ({ page }) => {
  await connect(page);
  await openRecordings(page);
  await page.getByLabel("Name of the recording").fill("clock check");
  await page.getByRole("button", { name: "Record", exact: true }).click();

  const clock = page.getByTestId("recording-clock");
  await expect(clock).toHaveText(/^0:00:0\d$/);
  await expect(clock).not.toHaveText("0:00:00", { timeout: 3000 });
});

test("lists a recording by hand under its name once it ends", async ({
  page,
}) => {
  await connect(page);

  await recordFor(page, "bench run");

  const row = page
    .getByTestId("recording")
    .filter({ hasText: "bench run" })
    .first();
  await expect(row).toContainText(MACHINE);
  await expect(row.getByRole("button", { name: /^Keep/ })).toHaveCount(0);
  // One line, cut short, however long the folder's path.
  const folder = await page.getByTestId("recordings-folder").boundingBox();
  expect(folder?.height).toBeLessThan(20);
  await page.screenshot({ path: "test-results/recordings-page.png" });
});

test("records by hand from beside the plots", async ({ page }) => {
  await connect(page);
  const header = page.locator("header");

  await header.getByRole("button", { name: "Record", exact: true }).click();

  await expect(recordingsButton(page)).toHaveAttribute(
    "data-recording",
    "named",
  );
  await expect(page.getByTestId("trace-view")).toBeVisible();
  await page.waitForTimeout(1000);
  await header.getByRole("button", { name: "End recording" }).click();
  await expect(recordingsButton(page)).toHaveAttribute(
    "data-recording",
    "auto",
  );
  await openRecordings(page);
  // Named for when it started, and kept.
  const made = page
    .getByTestId("recording")
    .filter({ hasNotText: "Recording now" })
    .filter({ hasText: /^Recording/ });
  await expect(made.first()).toBeVisible();
  await expect(made.first().getByRole("button", { name: /^Keep/ })).toHaveCount(
    0,
  );
});

test("plays a recording back in place of the live view, and goes back", async ({
  page,
}) => {
  await connect(page);
  await recordFor(page, "playback run");

  await page
    .getByRole("button", { name: "Play back playback run" })
    .first()
    .click();

  const bar = page.getByTestId("playback");
  await expect(bar).toContainText("Playing back");
  await expect(bar).toContainText("playback run");
  // The recorded signals are listed and plotted.
  await page
    .getByRole("searchbox", { name: "Search signals" })
    .fill("motor1/position");
  await expect(signalOption(page, "motor1/position")).toBeVisible();
  await page.getByRole("searchbox", { name: "Search signals" }).fill("");
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
  await expect(
    page.getByRole("button", { name: "End", exact: true }),
  ).toBeVisible();
  // The past cannot be driven: the machine's other pages wait for live.
  await expect(
    page.getByRole("navigation", { name: "Places" }).getByRole("link", {
      name: "Control",
    }),
  ).toHaveCount(0);
  await page.screenshot({ path: "test-results/recording-playback.png" });

  await page.getByRole("button", { name: "Back to live" }).click();

  await expect(bar).toHaveCount(0);
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");
});

test("keeps the recording being made, and carries on recording", async ({
  page,
}) => {
  await connect(page);
  await openRecordings(page);
  const now = page
    .getByTestId("recording")
    .filter({ hasText: "Recording now" });
  await expect(now).toHaveCount(1);

  await now.getByRole("button", { name: /^Keep/ }).click();

  // The kept one is finished and listed with how long it ran; a new one carries on.
  await expect(now).toHaveCount(1);
  const finished = page
    .getByTestId("recording")
    .filter({ hasNotText: "Recording now" })
    .filter({ hasText: MACHINE });
  await expect(finished.first()).toBeVisible();
  await expect(
    finished.first().getByRole("button", { name: /^Keep/ }),
  ).toHaveCount(0);
});

/** Runs the palette item that `typed` picks first, once it is `expected`. */
async function runFromPalette(page: Page, typed: string, expected: string) {
  await page.keyboard.press("Meta+k");
  const palette = page.getByRole("dialog", { name: "Search or run" });
  await expect(palette.getByRole("combobox")).toBeFocused();
  await page.keyboard.type(typed);
  await expect(palette.getByRole("option", { selected: true })).toContainText(
    expected,
  );
  await page.keyboard.press("Enter");
}

test("opens the recordings from the command palette", async ({ page }) => {
  await runFromPalette(page, "recordings", "Go to Recordings");

  await expect(recordingsHeading(page)).toBeVisible();
});

test("goes back to live from the command palette", async ({ page }) => {
  await connect(page);
  await recordFor(page, "palette run");
  await page
    .getByRole("button", { name: "Play back palette run" })
    .first()
    .click();
  await expect(page.getByTestId("playback")).toBeVisible();

  await runFromPalette(page, "back to live", "Back to live");

  await expect(page.getByTestId("playback")).toHaveCount(0);
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected");
});
