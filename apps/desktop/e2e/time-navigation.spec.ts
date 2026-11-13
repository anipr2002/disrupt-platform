import { expect, type Page, test } from "@playwright/test";
import {
  columnCoverage,
  frameCount,
  gridShare,
  openPlot,
  plots,
  traceView,
} from "./helpers";

const liveButton = (page: Page) => page.getByRole("button", { name: "Live" });

/** The body of the first plot, which is where the pointer does its work. */
const plot = (page: Page) => plots(page).first().getByTestId("plot-body");

/** The length of the window on screen, in nanoseconds. */
const spanNs = async (page: Page) =>
  Number(await page.getByTestId("view-span").getAttribute("data-span-ns"));

/** The time axis labels, left to right, with where each one sits. */
async function ticks(page: Page) {
  return page
    .getByTestId("time-axis")
    .locator("span")
    .evaluateAll((labels) =>
      labels.map((label) => ({
        text: label.textContent ?? "",
        left: label.getBoundingClientRect().left,
        width: label.getBoundingClientRect().width,
      })),
    );
}

/** Drags across the first plot by `dx` CSS pixels, starting from its centre. */
async function drag(page: Page, dx: number) {
  const box = await plot(page).boundingBox();
  if (!box) throw new Error("the plot is not on screen");
  const x = box.x + box.width / 2;
  const y = box.y + box.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + dx / 2, y, { steps: 4 });
  await page.mouse.move(x + dx, y, { steps: 4 });
  await page.mouse.up();
}

/** Puts the cursor over the first plot, `across` of the way from its left edge. */
async function hover(page: Page, across: number) {
  const box = await plot(page).boundingBox();
  if (!box) throw new Error("the plot is not on screen");
  await page.mouse.move(box.x + box.width * across, box.y + box.height / 2);
}

/** Turns the wheel by `deltaY` with the control key held, which is how a zoom arrives. */
async function zoomWheel(page: Page, deltaY: number) {
  await page.keyboard.down("Control");
  await page.mouse.wheel(0, deltaY);
  await page.keyboard.up("Control");
}

/**
 * How many frames arrive in a third of a second. A paused plot has nothing new to ask
 * for, so this settles at zero; time has to pass to see that nothing happens.
 */
async function framesArriving(page: Page) {
  const before = await frameCount(page);
  await page.waitForTimeout(350);
  return (await frameCount(page)) - before;
}

test.describe("following and pausing", () => {
  test("the plots follow the newest data to begin with", async ({ page }) => {
    await openPlot(page);

    await expect(liveButton(page)).toHaveAttribute("aria-pressed", "true");
  });

  test("dragging a plot stops it following", async ({ page }) => {
    await openPlot(page);

    await drag(page, 200);

    await expect(liveButton(page)).toHaveAttribute("aria-pressed", "false");
  });

  test("a paused view stops asking the engine for frames", async ({ page }) => {
    await openPlot(page);

    await drag(page, 200);

    await expect.poll(() => framesArriving(page)).toBe(0);
  });

  test("the Live button goes back to following", async ({ page }) => {
    await openPlot(page);
    await drag(page, 200);
    await expect.poll(() => framesArriving(page)).toBe(0);

    await liveButton(page).click();

    await expect(liveButton(page)).toHaveAttribute("aria-pressed", "true");
    await expect.poll(() => framesArriving(page)).toBeGreaterThan(0);
  });

  test("the left arrow key pauses and the End key resumes", async ({
    page,
  }) => {
    await openPlot(page);
    await traceView(page).focus();

    await page.keyboard.press("ArrowLeft");
    await expect(liveButton(page)).toHaveAttribute("aria-pressed", "false");

    await page.keyboard.press("End");
    await expect(liveButton(page)).toHaveAttribute("aria-pressed", "true");
  });
});

test.describe("panning", () => {
  test("dragging to the right brings earlier times into view", async ({
    page,
  }) => {
    await openPlot(page);
    await drag(page, 100);
    const before = await ticks(page);

    await drag(page, 400);

    // The same labels, further right or gone: the first label is now an earlier time.
    await expect
      .poll(async () => (await ticks(page))[0].text < before[0].text)
      .toBe(true);
  });

  test("a view panned back into the history still draws an unbroken trace", async ({
    page,
  }) => {
    await openPlot(page);
    await page.getByRole("button", { name: "1 min" }).click();

    await drag(page, 500);
    await expect.poll(() => framesArriving(page)).toBe(0);

    expect(await columnCoverage(page, plots(page).first())).toBeGreaterThan(
      0.97,
    );
  });
});

test.describe("zooming", () => {
  test("scrolling up with the control key held shortens the window", async ({
    page,
  }) => {
    await openPlot(page);
    const before = await spanNs(page);
    await hover(page, 0.5);

    await zoomWheel(page, -300);

    await expect.poll(() => spanNs(page)).toBeLessThan(before);
  });

  test("scrolling down with the control key held lengthens the window", async ({
    page,
  }) => {
    await openPlot(page);
    const before = await spanNs(page);
    await hover(page, 0.5);

    await zoomWheel(page, 300);

    await expect.poll(() => spanNs(page)).toBeGreaterThan(before);
  });

  test("a plain scroll leaves the window as it is", async ({ page }) => {
    await openPlot(page);
    const before = await spanNs(page);
    await hover(page, 0.5);

    await page.mouse.wheel(0, -300);
    // A zoom by nothing, so the plain scroll before it has certainly been handled.
    await zoomWheel(page, 0);

    expect(await spanNs(page)).toBe(before);
  });

  test("the plus key shortens the window", async ({ page }) => {
    await openPlot(page);
    const before = await spanNs(page);
    await traceView(page).focus();

    await page.keyboard.press("+");

    await expect.poll(() => spanNs(page)).toBeLessThan(before);
  });

  test("zooming keeps following when the plots were following", async ({
    page,
  }) => {
    await openPlot(page);
    await hover(page, 0.5);

    await zoomWheel(page, -300);

    await expect(liveButton(page)).toHaveAttribute("aria-pressed", "true");
  });

  test("a window that is not one of the presets is shown in words", async ({
    page,
  }) => {
    await openPlot(page);
    await traceView(page).focus();

    await page.keyboard.press("+");

    await expect(page.getByTestId("view-span")).toBeVisible();
    await expect(page.getByTestId("view-span")).toHaveText("8 s");
  });

  test("a preset window is not repeated in words beside its own button", async ({
    page,
  }) => {
    await openPlot(page);

    await page.getByRole("button", { name: "1 min" }).click();

    await expect(page.getByRole("button", { name: "1 min" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await expect(page.getByTestId("view-span")).toBeHidden();
  });

  test("zooming in to a few samples never leaves a plot blank", async ({
    page,
  }, info) => {
    await openPlot(page);
    await hover(page, 0.5);

    // Each movement can at most halve the window; keep going until it is 5 ms or less.
    await expect(async () => {
      await zoomWheel(page, -2_000);
      expect(await spanNs(page)).toBeLessThanOrEqual(5e6);
    }).toPass();

    await page.screenshot({ path: info.outputPath("zoomed-in.png") });
    expect(await columnCoverage(page, plots(page).first())).toBeGreaterThan(
      0.97,
    );
  });
});

test.describe("the time axis", () => {
  test("labels several times of day, in order from left to right", async ({
    page,
  }) => {
    await openPlot(page);
    await drag(page, 100); // paused, so the labels hold still while they are read

    const labels = await ticks(page);

    expect(labels.length).toBeGreaterThanOrEqual(3);
    expect(labels.map((label) => label.text)).toEqual(
      labels.map((label) => label.text).toSorted(),
    );
    expect(labels.map((label) => label.left)).toEqual(
      labels.map((label) => label.left).toSorted((a, b) => a - b),
    );
  });

  test("labels look like times of day", async ({ page }) => {
    await openPlot(page);
    await drag(page, 100);

    const [first] = await ticks(page);

    expect(first.text).toMatch(/^\d\d:\d\d(:\d\d)?$/);
  });

  test("draws a faint line up the plots at each label, and none in between", async ({
    page,
  }) => {
    await openPlot(page);
    await drag(page, 100);
    await expect.poll(() => framesArriving(page)).toBe(0);
    const [, second, third] = await ticks(page);
    const centre = (label: { left: number; width: number }) =>
      label.left + label.width / 2;

    const onTick = await gridShare(page, centre(second));
    const between = await gridShare(page, (centre(second) + centre(third)) / 2);

    expect(onTick).toBeGreaterThan(0.3);
    expect(between).toBeLessThan(0.1);
  });

  test("shows fractions of a second once zoomed in far enough", async ({
    page,
  }) => {
    await openPlot(page);

    await page.getByRole("button", { name: "100 ms" }).click();

    await expect
      .poll(async () => (await ticks(page))[0]?.text ?? "")
      .toMatch(/^\d\d:\d\d:\d\d\.\d{3}$/);
  });
});
