import { expect, type Locator, type Page, test } from "@playwright/test";
import {
  describeAt,
  formatDuration,
  measure,
} from "../src/components/trace-panel/readout";
import { DataLink, type Reading } from "../src/lib/datalink/client";
import { openPlot, plots, traceView } from "./helpers";

/**
 * Asks the engine directly, over a link of the test's own, what the app should be
 * showing. The address and token are the development defaults the app also uses.
 */
async function engineRead(names: string[], t0Ns: bigint, t1Ns: bigint) {
  const link = await DataLink.connect({
    url: "ws://127.0.0.1:4780",
    token: "dev",
  });
  try {
    const { signals } = await link.catalog();
    const ids = names.map((name) => {
      const found = signals.find((signal) => signal.name === name);
      if (!found) throw new Error(`the engine has no signal ${name}`);
      return found.id;
    });
    return await link.read({ signals: ids, t0Ns, t1Ns });
  } finally {
    link.close();
  }
}

/** The stretch of time an element says it covers, from its data attributes. */
async function timesOf(element: Locator) {
  const [t0, t1] = await Promise.all([
    element.getAttribute("data-t0-ns"),
    element.getAttribute("data-t1-ns"),
  ]);
  if (!t0 || !t1) throw new Error("the element names no times");
  return { t0Ns: BigInt(t0), t1Ns: BigInt(t1) };
}

/** Moves the pointer to a fraction of the way across a plot's drawing area. */
async function pointAt(page: Page, plot: Locator, fraction: number) {
  const box = await plot.getByTestId("plot-body").boundingBox();
  if (!box) throw new Error("the plot is not on screen");
  await page.mouse.move(box.x + box.width * fraction, box.y + box.height / 2);
  return box;
}

/** Steps back in time, so what is under the pointer stays put. */
async function pause(page: Page) {
  await traceView(page).focus();
  await page.keyboard.press("ArrowLeft");
  await expect(page.getByRole("button", { name: "Live" })).toHaveAttribute(
    "aria-pressed",
    "false",
  );
}

const readout = (plot: Locator, name: string) =>
  plot.locator(`[data-testid="plot-readout"][data-signal="${name}"]`);

const measurement = (page: Page) =>
  page.getByRole("region", { name: "Measurement" });

/**
 * Shift-drags across the first plot from one fraction of its width to another, and
 * waits for the Measurement panel to finish opening. It slides open over 200 ms and
 * the plots narrow as it does, so anything read off them before then, such as where
 * the marked stretch is, belongs to a layout that is still moving.
 */
async function measureAcross(page: Page, from: number, to: number) {
  const box = await pointAt(page, plots(page).first(), from);
  await page.keyboard.down("Shift");
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * to, box.y + box.height / 2, {
    steps: 8,
  });
  await page.mouse.up();
  await page.keyboard.up("Shift");
  await expect(measurement(page)).toBeVisible();
  await page
    .locator('[data-panel="measurement"]')
    .evaluate((panel) =>
      Promise.all(
        panel.getAnimations({ subtree: true }).map((motion) => motion.finished),
      ),
    );
}

test.describe("the crosshair", () => {
  test("follows the pointer across every plot", async ({ page }) => {
    await openPlot(page);

    const box = await pointAt(page, plots(page).nth(1), 0.4);

    const line = await page.getByTestId("crosshair").boundingBox();
    expect(line?.x).toBeCloseTo(box.x + box.width * 0.4, -0.5);
    expect(line?.height).toBeGreaterThan(box.height * 3);
  });

  test("gives the time of day under the pointer to the millisecond", async ({
    page,
  }) => {
    await openPlot(page);

    await pointAt(page, plots(page).first(), 0.5);

    await expect(page.getByTestId("crosshair-time")).toHaveText(
      /^\d\d:\d\d:\d\d\.\d{3}$/,
    );
  });

  test("goes away when the pointer leaves the plots", async ({ page }) => {
    await openPlot(page);
    await pointAt(page, plots(page).first(), 0.5);

    await page.mouse.move(2, 2);

    await expect(page.getByTestId("crosshair")).toBeHidden();
    await expect(page.getByTestId("crosshair-time")).toBeHidden();
  });
});

test.describe("reading values", () => {
  test("gives each signal's value under the pointer, as the engine stores it", async ({
    page,
  }) => {
    await openPlot(page);
    await pause(page);
    const plot = plots(page).first();

    await pointAt(page, plot, 0.6);

    const crosshair = page.getByTestId("crosshair");
    await expect(readout(plot, "synthetic/0")).not.toBeEmpty();
    const { t0Ns, t1Ns } = await timesOf(crosshair);
    const [expected] = await engineRead(["synthetic/0"], t0Ns, t1Ns);
    await expect(readout(plot, "synthetic/0")).toHaveText(describeAt(expected));
  });

  test("reads the pixel under the pointer, not a wider stretch", async ({
    page,
  }) => {
    await openPlot(page);
    await pause(page);

    await pointAt(page, plots(page).first(), 0.6);

    const crosshair = page.getByTestId("crosshair");
    const box = await traceView(page).boundingBox();
    const span = await page
      .getByTestId("view-span")
      .getAttribute("data-span-ns");
    const pixelNs = Number(span) / ((box?.width ?? 1) * 2);
    // The time of day the crosshair shows, to the millisecond, must fall in the
    // stretch it read. Both are local time; the test runs where the browser does.
    const labelMs = async () => {
      const [h, m, s, ms] = (
        (await page.getByTestId("crosshair-time").textContent()) ?? ""
      )
        .split(/[:.]/)
        .map(Number);
      return ((h * 60 + m) * 60 + s) * 1000 + ms;
    };
    const localMs = (ns: bigint) => {
      const date = new Date(Number(ns / BigInt(1e6)));
      return date.getTime() - new Date(date).setHours(0, 0, 0, 0);
    };
    await expect
      .poll(async () => {
        const { t0Ns, t1Ns } = await timesOf(crosshair).catch(() => ({
          t0Ns: BigInt(0),
          t1Ns: BigInt(0),
        }));
        const at = await labelMs();
        return (
          Number(t1Ns - t0Ns) <= Math.ceil(pixelNs) &&
          at >= localMs(t0Ns) - 1 &&
          at <= localMs(t1Ns) + 1
        );
      })
      .toBe(true);
  });

  test("gives every signal of a plot a reading", async ({ page }) => {
    await openPlot(page);
    await page
      .getByRole("option", { name: "synthetic/5", exact: true })
      .click();
    const plot = plots(page).first();

    await pointAt(page, plot, 0.5);

    await expect(readout(plot, "synthetic/0")).not.toBeEmpty();
    await expect(readout(plot, "synthetic/5")).not.toBeEmpty();
  });

  test("gives the newest values when the pointer is not over the plots", async ({
    page,
  }) => {
    await openPlot(page);

    await page.mouse.move(2, 2);

    await expect(readout(plots(page).first(), "synthetic/0")).toHaveText(
      /^-?[\d,.]+(E-?\d+)?$/,
    );
  });
});

test.describe("measuring", () => {
  test("Shift-dragging across a plot measures the time between the two ends", async ({
    page,
  }) => {
    await openPlot(page);
    await pause(page);

    await measureAcross(page, 0.3, 0.7);

    const band = page.getByTestId("measure-band");
    const { t0Ns, t1Ns } = await timesOf(band);
    await expect(measurement(page).getByTestId("measure-duration")).toHaveText(
      formatDuration(t1Ns - t0Ns),
    );
    // Four tenths of a ten second window.
    expect(Number(t1Ns - t0Ns) / 1e9).toBeCloseTo(4, 1);
  });

  test("gives what each signal did in between, as the engine stores it", async ({
    page,
  }) => {
    await openPlot(page);
    await pause(page);

    await measureAcross(page, 0.2, 0.5);

    const { t0Ns, t1Ns } = await timesOf(page.getByTestId("measure-band"));
    const [expected] = (await engineRead(
      ["synthetic/0"],
      t0Ns,
      t1Ns,
    )) as Reading[];
    const row = measure(expected);
    const shown = measurement(page).locator(
      '[data-testid="measured-signal"][data-signal="synthetic/0"]',
    );
    const { count, direction, ...perSignal } = row;
    for (const [field, text] of Object.entries(perSignal)) {
      await expect(shown.locator(`[data-field="${field}"]`)).toHaveText(text);
    }
    // Every demo signal is sampled at the same rate, so the count is given once.
    await expect(measurement(page).getByTestId("shared-count")).toHaveText(
      `${count} samples`,
    );
  });

  test("lists every signal on screen", async ({ page }) => {
    await openPlot(page);

    await measureAcross(page, 0.2, 0.5);

    await expect(measurement(page).getByTestId("measured-signal")).toHaveCount(
      4,
    );
  });

  test("works dragging right to left as well", async ({ page }) => {
    await openPlot(page);
    await pause(page);

    await measureAcross(page, 0.7, 0.3);

    const { t0Ns, t1Ns } = await timesOf(page.getByTestId("measure-band"));
    expect(Number(t1Ns - t0Ns) / 1e9).toBeCloseTo(4, 1);
  });

  test("a drag without Shift moves through time and measures nothing", async ({
    page,
  }) => {
    await openPlot(page);
    const box = await pointAt(page, plots(page).first(), 0.3);

    // Rightwards, towards older data, so the view stops following.
    await page.mouse.down();
    await page.mouse.move(box.x + box.width * 0.6, box.y + 20, { steps: 8 });
    await page.mouse.up();

    await expect(measurement(page)).toBeHidden();
    await expect(page.getByRole("button", { name: "Live" })).toHaveAttribute(
      "aria-pressed",
      "false",
    );
  });

  test("Escape ends the measurement", async ({ page }) => {
    await openPlot(page);
    await measureAcross(page, 0.2, 0.5);

    await page.keyboard.press("Escape");

    await expect(measurement(page)).toBeHidden();
    await expect(page.getByTestId("measure-band")).toBeHidden();
  });

  test("its close button ends the measurement", async ({ page }) => {
    await openPlot(page);
    await measureAcross(page, 0.2, 0.5);

    await measurement(page)
      .getByRole("button", { name: "End measurement" })
      .click();

    await expect(measurement(page)).toBeHidden();
  });

  test("the marked stretch stays on the same times when the view moves", async ({
    page,
  }) => {
    await openPlot(page);
    await pause(page);
    await measureAcross(page, 0.4, 0.6);
    const band = page.getByTestId("measure-band");
    const before = await band.boundingBox();
    const times = await timesOf(band);

    await traceView(page).focus();
    await page.keyboard.press("ArrowLeft");

    await expect
      .poll(async () => (await band.boundingBox())?.x)
      .toBeGreaterThan((before?.x ?? 0) + 20);
    expect(await timesOf(band)).toEqual(times);
  });
});

test.describe("readings in the legend", () => {
  for (const [window, zoomsIn] of [
    ["10 s, where every pixel holds a range", 0],
    ["3.3 s, where readings switch between one value and a range", 5],
  ] as const) {
    test(`do not move what comes after them as the values change, at ${window}`, async ({
      page,
    }) => {
      await openPlot(page);
      await traceView(page).focus();
      for (let i = 0; i < zoomsIn; i++) await page.keyboard.press("+");
      await page
        .getByRole("option", { name: "synthetic/5", exact: true })
        .click();
      await page
        .getByRole("option", { name: "synthetic/12", exact: true })
        .click();
      const plot = plots(page).first();
      const sweep = async () => {
        const seen: string[] = [];
        for (let step = 0; step <= 40; step++) {
          await pointAt(page, plot, step / 40);
          // Wait for this column's reading before measuring.
          await page.waitForTimeout(40);
          // Read in one round trip: the page takes in the live plot's frames, which
          // WebKit copies to Playwright, so each round trip waits behind them, and
          // three a step outlasted the test under the full suite's load.
          seen.push(
            await plot.evaluate((node) => {
              const chips = node.querySelectorAll(
                '[data-testid="plot-signal"]',
              );
              const at = (chip: Element | undefined) => {
                const box = chip?.getBoundingClientRect();
                return `${box?.x}|${box?.y}`;
              };
              const reading = node.querySelector(
                '[data-testid="plot-readout"][data-signal="synthetic/0"]',
              );
              return `${at(chips[1])}|${at(chips[2])}|${reading?.getBoundingClientRect().width}`;
            }),
          );
        }
        return new Set(seen);
      };

      // The first sweep shows every kind of value once; after that nothing may move.
      await sweep();
      const places = await sweep();

      expect([...places]).toHaveLength(1);
    });
  }
});

test.describe("how readings look", () => {
  const fontOf = (element: Locator) =>
    element.evaluate((node) => getComputedStyle(node).fontFamily);

  test("legend readings are written in the mono face", async ({ page }) => {
    await openPlot(page);

    expect(await fontOf(readout(plots(page).first(), "synthetic/0"))).toMatch(
      /^"?Geist Mono/,
    );
  });

  test("measured numbers are written in the mono face", async ({ page }) => {
    await openPlot(page);
    await measureAcross(page, 0.2, 0.5);

    const change = measurement(page).locator('[data-field="change"]').first();
    await expect(change).not.toBeEmpty();
    expect(await fontOf(change)).toMatch(/^"?Geist Mono/);
    expect(
      await fontOf(measurement(page).getByTestId("measure-duration")),
    ).toMatch(/^"?Geist Mono/);
  });

  test("names stay in the text face", async ({ page }) => {
    await openPlot(page);
    await measureAcross(page, 0.2, 0.5);

    const name = measurement(page)
      .getByTestId("measured-signal")
      .first()
      .getByRole("heading");
    expect(await fontOf(name)).toMatch(/^"?Inter/);
  });
});

test.describe("the change badge", () => {
  /** Whether a CSS colour is mostly green, mostly red, or neither. */
  const hue = (colour: string) => {
    const [r, g, b] = (colour.match(/[\d.]+/g) ?? []).map(Number);
    if (g > r + 30 && g > b) return "green";
    if (r > g + 30 && r > b) return "red";
    return "grey";
  };

  test("points and is coloured the way each value went", async ({ page }) => {
    await openPlot(page);
    await pause(page);
    await measureAcross(page, 0.2, 0.5);

    const { t0Ns, t1Ns } = await timesOf(page.getByTestId("measure-band"));
    const expected = await engineRead(
      ["synthetic/0", "synthetic/1", "synthetic/2", "synthetic/3"],
      t0Ns,
      t1Ns,
    );
    for (const [index, reading] of expected.entries()) {
      const { direction } = measure(reading);
      const badge = measurement(page)
        .getByTestId("measured-signal")
        .nth(index)
        .getByTestId("change-badge");
      await expect(badge).toHaveAttribute("data-direction", direction ?? "");
      // Colours come as oklch(); painting one pixel turns it into red, green, blue.
      const colour = await badge.evaluate((node) => {
        const context = document.createElement("canvas").getContext("2d");
        if (!context) throw new Error("no 2D context");
        context.fillStyle = getComputedStyle(node).color;
        context.fillRect(0, 0, 1, 1);
        return `rgb(${context.getImageData(0, 0, 1, 1).data.slice(0, 3).join(",")})`;
      });
      expect(hue(colour)).toBe(
        direction === "up" ? "green" : direction === "down" ? "red" : "grey",
      );
      const arrow =
        direction === "up"
          ? "arrow-up-1"
          : direction === "down"
            ? "arrow-down-1"
            : null;
      if (arrow) {
        await expect(badge.locator(`[data-icon="${arrow}"]`)).toBeVisible();
      } else {
        await expect(badge.locator("[data-icon]")).toHaveCount(0);
      }
    }
  });
});

test.describe("the measurement panel", () => {
  // The suite asks for less motion (playwright.config.ts); these tests are of the motion.
  test.use({ contextOptions: { reducedMotion: "no-preference" } });

  const panel = (page: Page) => page.locator('[data-panel="measurement"]');
  const duration = (element: Locator) =>
    element.evaluate((node) => getComputedStyle(node).transitionDuration);

  test("slides in when a stretch is marked", async ({ page }) => {
    await openPlot(page);

    await measureAcross(page, 0.2, 0.5);

    await expect(measurement(page)).toBeVisible();
    expect(await duration(panel(page))).toBe("0.2s");
  });

  test("slides out when its close button is pressed", async ({ page }) => {
    await openPlot(page);
    await measureAcross(page, 0.2, 0.5);

    await measurement(page)
      .getByRole("button", { name: "End measurement" })
      .click();

    expect(await duration(panel(page))).toBe("0.2s");
    await expect(measurement(page)).toBeHidden();
  });

  test("goes at once when Escape is pressed", async ({ page }) => {
    await openPlot(page);
    await measureAcross(page, 0.2, 0.5);

    await page.keyboard.press("Escape");

    expect(await duration(panel(page))).toBe("0s");
  });

  test("keeps its figures while it slides out", async ({ page }) => {
    await openPlot(page);
    await measureAcross(page, 0.2, 0.5);
    const change = measurement(page).locator('[data-field="change"]').first();
    await expect(change).not.toBeEmpty();
    const text = await change.textContent();

    await measurement(page)
      .getByRole("button", { name: "End measurement" })
      .click();

    expect(
      await page
        .locator('[data-panel="measurement"] [data-field="change"]')
        .first()
        .textContent(),
    ).toBe(text);
  });

  test("gives the samples once when every signal has the same number", async ({
    page,
  }) => {
    await openPlot(page);

    await measureAcross(page, 0.2, 0.5);

    await expect(measurement(page).getByTestId("shared-count")).toHaveText(
      /^[\d,]+ samples$/,
    );
  });
});
