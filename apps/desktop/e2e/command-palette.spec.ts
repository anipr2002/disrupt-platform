import { expect, type Locator, type Page, test } from "@playwright/test";
import { openPlot, plotSignals, plots } from "./helpers";

/**
 * The command palette, on the demo engine's identical sine waves. What it does for a
 * connected machine (controls, Stop) is in `machine.spec.ts`, which has a machine.
 *
 * The browser under test says it is a Mac, so the shortcut is ⌘K.
 */

const palette = (page: Page) =>
  page.getByRole("dialog", { name: "Search or run" });
const search = (page: Page) =>
  palette(page).getByRole("combobox", {
    name: "Search topics, panels and actions",
  });
const highlighted = (page: Page) =>
  palette(page).getByRole("option", { selected: true });

async function openPalette(page: Page) {
  await page.keyboard.press("Meta+k");
  await expect(search(page)).toBeFocused();
}

/** Opens the palette, types `query` and runs the best match with Enter. */
async function runFromPalette(page: Page, query: string, expected: string) {
  await openPalette(page);
  await page.keyboard.type(query);
  await expect(highlighted(page)).toHaveText(expected);
  await page.keyboard.press("Enter");
  await expect(palette(page)).toBeHidden();
}

test.beforeEach(async ({ page }) => {
  await page.goto("/");
  // Each test starts with nothing saved: the default plots and the signal list shown.
  await page.evaluate(() => localStorage.clear());
  await openPlot(page);
});

test("opens with the shortcut, ready to type into", async ({ page }) => {
  await page.keyboard.press("Meta+k");

  await expect(palette(page)).toBeVisible();
  await expect(search(page)).toBeFocused();
});

test("opens from its button in the header", async ({ page }) => {
  await page.getByRole("button", { name: /^Search or run/ }).click();

  await expect(search(page)).toBeFocused();
});

test("closes when the shortcut is pressed again", async ({ page }) => {
  await openPalette(page);

  await page.keyboard.press("Meta+k");

  await expect(palette(page)).toBeHidden();
});

test("lists actions before anything is typed, the first highlighted", async ({
  page,
}) => {
  await openPalette(page);

  await expect(
    palette(page).getByRole("group", { name: "Actions" }),
  ).toBeVisible();
  await expect(highlighted(page)).toHaveText("Add a plot");
  // Signals wait to be searched for.
  await expect(
    palette(page).getByRole("option", { name: /synthetic/ }),
  ).toHaveCount(0);
});

test("plots a signal found by typing, in the plot being edited", async ({
  page,
}) => {
  await runFromPalette(page, "synthetic/5", "Plot synthetic/5");

  expect((await plotSignals(page))[0]).toEqual(["synthetic/0", "synthetic/5"]);
});

test("takes a signal off the plot being edited", async ({ page }) => {
  await runFromPalette(page, "synthetic/0", "Remove synthetic/0");

  expect((await plotSignals(page))[0]).toEqual([]);
});

test("adds a plot", async ({ page }) => {
  await runFromPalette(page, "add plot", "Add a plot");

  await expect(plots(page)).toHaveCount(5);
});

test("hides the signal list, giving the keyboard back to the plots' side", async ({
  page,
}) => {
  await runFromPalette(page, "hide list", "Hide signal list⌘B");

  await expect(
    page.getByRole("button", { name: "Show signal list" }),
  ).toBeVisible();
  await expect(
    page.getByRole("searchbox", { name: "Search signals" }),
  ).toBeHidden();
});

test("keeps the keyboard in reach when hiding the list it came from", async ({
  page,
}) => {
  await page.getByRole("searchbox", { name: "Search signals" }).focus();

  await runFromPalette(page, "hide list", "Hide signal list⌘B");

  await expect(
    page.getByRole("button", { name: "Show signal list" }),
  ).toBeFocused();
});

test("moves the highlight with the arrow keys, wrapping at the ends", async ({
  page,
}) => {
  await openPalette(page);
  const options = palette(page).getByRole("option");
  const count = await options.count();

  await page.keyboard.press("ArrowDown");
  await expect(options.nth(1)).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowUp");

  await expect(options.nth(count - 1)).toHaveAttribute("aria-selected", "true");
  await expect(search(page)).toBeFocused();
});

test("runs an item that is clicked", async ({ page }) => {
  await openPalette(page);
  await page.keyboard.type("synthetic/7");

  await palette(page).getByRole("option", { name: "Plot synthetic/7" }).click();

  await expect(palette(page)).toBeHidden();
  expect((await plotSignals(page))[0]).toEqual(["synthetic/0", "synthetic/7"]);
});

test("says when nothing matches", async ({ page }) => {
  await openPalette(page);

  await page.keyboard.type("zzzz");

  await expect(palette(page)).toContainText("Nothing matches “zzzz”");
  await page.keyboard.press("Enter");
  await expect(palette(page)).toBeVisible();
});

test("starts afresh each time it opens", async ({ page }) => {
  await openPalette(page);
  await page.keyboard.type("synthetic");
  await page.keyboard.press("Escape");

  await openPalette(page);

  await expect(search(page)).toHaveValue("");
  await expect(highlighted(page)).toHaveText("Add a plot");
});

test("closes with Escape and gives the keyboard back where it was", async ({
  page,
}) => {
  const signals = page.getByRole("searchbox", { name: "Search signals" });
  await signals.fill("synthetic/1");
  await openPalette(page);

  await page.keyboard.press("Escape");

  await expect(palette(page)).toBeHidden();
  await expect(signals).toBeFocused();
  // Nothing typed into the palette reached the field.
  await expect(signals).toHaveValue("synthetic/1");
});

test("gives the keyboard back where it was after running an item", async ({
  page,
}) => {
  const signals = page.getByRole("searchbox", { name: "Search signals" });
  await signals.focus();

  await runFromPalette(page, "add plot", "Add a plot");

  await expect(signals).toBeFocused();
});

test("gives the keyboard back to its button when opened from it", async ({
  page,
}) => {
  const button = page.getByRole("button", { name: /^Search or run/ });
  await button.click();

  await page.keyboard.press("Escape");

  await expect(button).toBeFocused();
});

test("goes to the machines, ready to type an address", async ({ page }) => {
  // A viam-server only while Viam's pages are shown.
  await page.goto("/?viam=1#/");
  await expect(
    page.getByRole("heading", { name: "Machines", level: 1 }),
  ).toBeVisible();
  await runFromPalette(page, "connect viam", "Connect to a viam-server");

  await expect(
    page.getByRole("heading", { name: "Machines", level: 1 }),
  ).toBeVisible();
  await expect(page.getByLabel("Machine address")).toBeFocused();
});

test("goes to the machines on the way asked for: a bridge, a recording, a viam-server", async ({
  page,
}) => {
  const way = (testId: string) => page.getByTestId(testId);

  // From another page, before the machines are shown.
  await runFromPalette(page, "open recording", "Open recording");
  await expect(way("source-kind-files")).toHaveAttribute(
    "aria-checked",
    "true",
  );

  // And on the machines, already shown.
  await runFromPalette(page, "connect bridge", "Connect to a bridge");
  await expect(way("connect-bridge")).toHaveAttribute("aria-checked", "true");
  await expect(page.getByTestId("bridge-address")).toBeFocused();

  // A viam-server only while Viam's pages are shown.
  await page.goto("/?viam=1#/");
  await expect(
    page.getByRole("heading", { name: "Machines", level: 1 }),
  ).toBeVisible();
  await runFromPalette(page, "connect viam", "Connect to a viam-server");
  await expect(way("connect-viam")).toHaveAttribute("aria-checked", "true");
  await expect(page.getByLabel("Machine address")).toBeFocused();
});

test("goes to a place in the sidebar, found by what is done there", async ({
  page,
}) => {
  await runFromPalette(page, "rules", "Go to Agents");

  await expect(
    page.getByRole("heading", { name: "Agents", level: 1 }),
  ).toBeVisible();
});

test("leaves a measurement alone when Escape closes it", async ({ page }) => {
  const measurement = page.getByRole("region", { name: "Measurement" });
  // Paused, then Shift-dragged across the first plot, as people measure.
  await page.getByTestId("trace-view").focus();
  await page.keyboard.press("ArrowLeft");
  const box = await plots(page).first().getByTestId("plot-body").boundingBox();
  if (!box) throw new Error("the plot is not on screen");
  await page.mouse.move(box.x + box.width * 0.3, box.y + box.height / 2);
  await page.keyboard.down("Shift");
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * 0.7, box.y + box.height / 2, {
    steps: 8,
  });
  await page.mouse.up();
  await page.keyboard.up("Shift");
  await expect(measurement).toBeVisible();
  await openPalette(page);

  await page.keyboard.press("Escape");

  await expect(palette(page)).toBeHidden();
  await expect(measurement).toBeVisible();
});

test("marks only the highlighted row, and stays quiet otherwise", async ({
  page,
}) => {
  await openPalette(page);
  await page.keyboard.type("synth");
  await expect(highlighted(page)).toBeVisible();
  await page.screenshot({ path: "test-results/command-palette.png" });

  const background = (row: Locator) =>
    row.evaluate((element) => getComputedStyle(element).backgroundColor);
  const plain = palette(page).getByRole("option", { selected: false }).first();
  expect(await background(plain)).toBe("rgba(0, 0, 0, 0)");
  expect(await background(highlighted(page))).not.toBe("rgba(0, 0, 0, 0)");
});
