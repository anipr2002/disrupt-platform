import { expect, type Page, test } from "@playwright/test";
import {
  colourAmount,
  columnCoverage,
  frameCount,
  openPlot,
  plotSignals,
  plots,
  signalOption,
  signalsRequested,
  traceView,
} from "./helpers";

const search = (page: Page) =>
  page.getByRole("searchbox", { name: "Search signals" });

/** The labels on a plot's value axis, top to bottom, as numbers. */
async function axisValues(page: Page, plotIndex: number) {
  const labels = await plots(page)
    .nth(plotIndex)
    .getByTestId("value-axis")
    .locator("span")
    .allTextContents();
  return labels.map((label) => Number(label.replace(/,/g, "")));
}

test.describe("the signal list", () => {
  test("says how many signals the engine has", async ({ page }) => {
    await openPlot(page);

    await expect(page.getByTestId("signal-count")).toHaveText("24");
  });

  test("lists signals by name", async ({ page }) => {
    await openPlot(page);

    await expect(signalOption(page, "synthetic/0")).toBeVisible();
  });

  test("narrows to matching signals as you type", async ({ page }) => {
    await openPlot(page);

    await search(page).fill("synthetic/23");

    await expect(page.getByRole("option")).toHaveText(["synthetic/23"]);
  });

  test("says so when nothing matches", async ({ page }) => {
    await openPlot(page);

    await search(page).fill("gripper");

    await expect(page.getByText("No signal matches “gripper”")).toBeVisible();
  });

  test("marks the signals the active plot is showing", async ({ page }) => {
    await openPlot(page);

    await expect(signalOption(page, "synthetic/0")).toHaveAttribute(
      "aria-selected",
      "true",
    );
    await expect(signalOption(page, "synthetic/5")).toHaveAttribute(
      "aria-selected",
      "false",
    );
  });
});

test.describe("hiding the signal list", () => {
  const signalList = (page: Page) =>
    page.getByRole("listbox", { name: "Signals" });
  const hideButton = (page: Page) =>
    page.getByRole("button", { name: "Hide signal list" });
  const showButton = (page: Page) =>
    page.getByRole("button", { name: "Show signal list" });

  /** The left edge and width of the area the plots are drawn in. */
  async function plotArea(page: Page) {
    const box = await traceView(page).boundingBox();
    if (!box) throw new Error("the plots are not on screen");
    return { x: box.x, width: box.width };
  }

  test("hides the list when its button is pressed", async ({ page }) => {
    await openPlot(page);

    await hideButton(page).click();

    await expect(signalList(page)).toBeHidden();
    await expect(showButton(page)).toHaveAttribute("aria-expanded", "false");
  });

  test("gives the plots everything beside the sidebar once hidden", async ({
    page,
  }) => {
    await openPlot(page);
    // The page is a white inset beside the sidebar; the plots fill all of it.
    const inset = await page.getByTestId("page-inset").boundingBox();
    if (!inset) throw new Error("the page is not on screen");
    const sidebar = await page
      .getByRole("navigation", { name: "Places" })
      .boundingBox();
    if (!sidebar) throw new Error("the sidebar is not on screen");
    expect(inset.x).toBeGreaterThanOrEqual(sidebar.x + sidebar.width);

    await hideButton(page).click();

    await expect
      .poll(() => plotArea(page))
      .toEqual({ x: inset.x, width: inset.width });
  });

  test("draws the traces across the whole width once hidden", async ({
    page,
  }) => {
    await openPlot(page);

    await hideButton(page).click();

    // The canvas's own pixels must follow its new size, not be stretched to it.
    await expect
      .poll(() =>
        page
          .getByTestId("trace-canvas")
          .evaluate(
            (canvas: HTMLCanvasElement) =>
              canvas.width ===
              Math.round(canvas.clientWidth * window.devicePixelRatio),
          ),
      )
      .toBe(true);
    await expect
      .poll(() => columnCoverage(page, plots(page).first()))
      .toBeGreaterThan(0.95);
  });

  test("brings the list back, still searched, when pressed again", async ({
    page,
  }) => {
    await openPlot(page);
    await search(page).fill("synthetic/23");
    await hideButton(page).click();

    await showButton(page).click();

    await expect(page.getByRole("option")).toHaveText(["synthetic/23"]);
    await expect(search(page)).toHaveValue("synthetic/23");
    await expect(hideButton(page)).toHaveAttribute("aria-expanded", "true");
  });

  test("hides and shows with the editor's side bar shortcut", async ({
    page,
  }) => {
    await openPlot(page);
    await traceView(page).focus();

    await page.keyboard.press("ControlOrMeta+b");
    await expect(signalList(page)).toBeHidden();

    await page.keyboard.press("ControlOrMeta+b");
    await expect(signalList(page)).toBeVisible();
  });

  test("hands focus to its button when the list is hidden while typing in it", async ({
    page,
  }) => {
    await openPlot(page);
    await search(page).focus();

    await page.keyboard.press("ControlOrMeta+b");

    await expect(showButton(page)).toBeFocused();
  });

  test("stays hidden after the page is reloaded", async ({ page }) => {
    await openPlot(page);
    await hideButton(page).click();

    await page.reload();
    await expect.poll(() => frameCount(page)).toBeGreaterThan(0);

    await expect(signalList(page)).toBeHidden();
    await expect(showButton(page)).toBeVisible();
  });
});

test.describe("plots", () => {
  test("start as four plots showing the first four signals", async ({
    page,
  }) => {
    await openPlot(page);

    expect(await plotSignals(page)).toEqual([
      ["synthetic/0"],
      ["synthetic/1"],
      ["synthetic/2"],
      ["synthetic/3"],
    ]);
  });

  test("clicking a signal adds it to the active plot", async ({ page }) => {
    await openPlot(page);

    await signalOption(page, "synthetic/7").click();

    expect((await plotSignals(page))[0]).toEqual([
      "synthetic/0",
      "synthetic/7",
    ]);
  });

  test("clicking a signal the active plot shows takes it out again", async ({
    page,
  }) => {
    await openPlot(page);
    await signalOption(page, "synthetic/7").click();

    await signalOption(page, "synthetic/7").click();

    expect((await plotSignals(page))[0]).toEqual(["synthetic/0"]);
  });

  test("clicking a plot makes it the one signals are added to", async ({
    page,
  }) => {
    await openPlot(page);

    await plots(page).nth(2).getByTestId("plot-body").click();
    await signalOption(page, "synthetic/9").click();

    expect((await plotSignals(page))[2]).toEqual([
      "synthetic/2",
      "synthetic/9",
    ]);
  });

  test("a signal can be removed from its plot directly", async ({ page }) => {
    await openPlot(page);

    await plots(page)
      .nth(1)
      .getByRole("button", { name: "Remove synthetic/1 from this plot" })
      .click();

    expect((await plotSignals(page))[1]).toEqual([]);
  });

  test("Add plot adds an empty plot that asks for a signal", async ({
    page,
  }) => {
    await openPlot(page);

    await page.getByRole("button", { name: "Add plot" }).click();

    await expect(plots(page)).toHaveCount(5);
    await expect(
      plots(page).nth(4).getByText("Pick a signal from the list"),
    ).toBeVisible();
  });

  test("a new plot is the one the next signal goes to", async ({ page }) => {
    await openPlot(page);
    await page.getByRole("button", { name: "Add plot" }).click();

    await signalOption(page, "synthetic/11").click();

    expect((await plotSignals(page))[4]).toEqual(["synthetic/11"]);
  });

  test("a plot can be removed", async ({ page }) => {
    await openPlot(page);

    await plots(page)
      .nth(1)
      .getByRole("button", { name: "Remove plot" })
      .click();

    expect(await plotSignals(page)).toEqual([
      ["synthetic/0"],
      ["synthetic/2"],
      ["synthetic/3"],
    ]);
  });

  test("a plot can be moved down", async ({ page }) => {
    await openPlot(page);

    await plots(page)
      .first()
      .getByRole("button", { name: "Move plot down" })
      .click();

    expect((await plotSignals(page)).slice(0, 2)).toEqual([
      ["synthetic/1"],
      ["synthetic/0"],
    ]);
  });

  test("a plot can be moved up", async ({ page }) => {
    await openPlot(page);

    await plots(page)
      .nth(3)
      .getByRole("button", { name: "Move plot up" })
      .click();

    expect((await plotSignals(page)).slice(2)).toEqual([
      ["synthetic/3"],
      ["synthetic/2"],
    ]);
  });

  test("the arrangement is still there after the page is reloaded", async ({
    page,
  }) => {
    await openPlot(page);
    await signalOption(page, "synthetic/7").click();
    await plots(page)
      .nth(3)
      .getByRole("button", { name: "Remove plot" })
      .click();
    const arranged = await plotSignals(page);

    await page.reload();
    await expect.poll(() => frameCount(page)).toBeGreaterThan(0);

    expect(await plotSignals(page)).toEqual(arranged);
  });

  test("two signals in one plot are both drawn, each in its own colour", async ({
    page,
  }, info) => {
    await openPlot(page);
    await signalOption(page, "synthetic/7").click();
    const before = await frameCount(page);
    await expect.poll(() => frameCount(page)).toBeGreaterThan(before + 10);

    await page.screenshot({ path: info.outputPath("two-signals.png") });
    const first = plots(page).first();
    expect(await colourAmount(page, first, "#6d74f2")).toBeGreaterThan(0.5);
    expect(await colourAmount(page, first, "#e2701f")).toBeGreaterThan(0.5);
  });

  test("a plot with one signal draws nothing in the second colour", async ({
    page,
  }) => {
    await openPlot(page);

    expect(await colourAmount(page, plots(page).first(), "#e2701f")).toBe(0);
  });
});

test.describe("the value axis", () => {
  test("labels values from high at the top to low at the bottom", async ({
    page,
  }) => {
    await openPlot(page);

    const values = await axisValues(page, 0);

    expect(values.length).toBeGreaterThanOrEqual(2);
    expect(values).toEqual(values.toSorted((a, b) => b - a));
  });

  test("shows a range that has been fixed by hand", async ({ page }) => {
    await openPlot(page);
    const first = plots(page).first();

    await first.getByRole("button", { name: "Value range" }).click();
    await page.getByLabel("Lowest value").fill("-10");
    await page.getByLabel("Highest value").fill("10");
    await page.getByRole("button", { name: "Apply" }).click();

    await expect
      .poll(() => axisValues(page, 0))
      .toEqual(expect.arrayContaining([10, 0, -10]));
  });

  test("refuses a range whose highest value is not above its lowest", async ({
    page,
  }) => {
    await openPlot(page);
    await plots(page)
      .first()
      .getByRole("button", { name: "Value range" })
      .click();

    await page.getByLabel("Lowest value").fill("5");
    await page.getByLabel("Highest value").fill("1");
    await page.getByRole("button", { name: "Apply" }).click();

    await expect(
      page.getByText("The highest value must be above the lowest"),
    ).toBeVisible();
  });

  test("goes back to fitting the data when set to automatic", async ({
    page,
  }) => {
    await openPlot(page);
    const first = plots(page).first();
    await first.getByRole("button", { name: "Value range" }).click();
    await page.getByLabel("Lowest value").fill("-1000");
    await page.getByLabel("Highest value").fill("1000");
    await page.getByRole("button", { name: "Apply" }).click();
    await expect
      .poll(() => axisValues(page, 0))
      .toEqual(expect.arrayContaining([1000]));

    await first.getByRole("button", { name: "Value range" }).click();
    await page.getByRole("button", { name: "Automatic" }).click();

    await expect
      .poll(async () => Math.max(...(await axisValues(page, 0))))
      .toBeLessThan(100);
  });
});

test.describe("plots that are off screen", () => {
  /** Adds plots until there are ten, each showing a signal of its own. */
  async function tenPlots(page: Page) {
    for (let n = 4; n < 10; n++) {
      await page.getByRole("button", { name: "Add plot" }).click();
      await signalOption(page, `synthetic/${n}`).click();
    }
    await expect(plots(page)).toHaveCount(10);
  }

  test("are not asked for", async ({ page }) => {
    await openPlot(page);
    await tenPlots(page);
    await traceView(page).evaluate((view) => view.scrollTo(0, 0));

    // The counter is refreshed a few times a second; let it catch up with the page.
    const before = await frameCount(page);
    await expect.poll(() => frameCount(page)).toBeGreaterThan(before + 30);

    const requested = await signalsRequested(page);
    expect(requested).toBeGreaterThan(0);
    expect(requested).toBeLessThan(10);
  });

  test("are drawn once they are scrolled into view", async ({ page }) => {
    await openPlot(page);
    await tenPlots(page);

    await plots(page).last().scrollIntoViewIfNeeded();
    const before = await frameCount(page);
    await expect.poll(() => frameCount(page)).toBeGreaterThan(before + 10);

    expect(await columnCoverage(page, plots(page).last())).toBeGreaterThan(
      0.97,
    );
  });
});

test.describe("the signal list's motion", () => {
  // The suite asks for less motion (playwright.config.ts); these tests are of the motion.
  test.use({ contextOptions: { reducedMotion: "no-preference" } });

  const panel = (page: Page) => page.locator('[data-panel="signals"]');
  const duration = (page: Page) =>
    panel(page).evaluate((node) => getComputedStyle(node).transitionDuration);

  test("slides when its button is pressed", async ({ page }) => {
    await openPlot(page);

    await page.getByRole("button", { name: "Hide signal list" }).click();

    expect(await duration(page)).toBe("0.2s");
  });

  test("moves at once from the keyboard, where motion would only slow it", async ({
    page,
  }) => {
    await openPlot(page);
    await traceView(page).focus();

    await page.keyboard.press("ControlOrMeta+b");

    expect(await duration(page)).toBe("0s");
  });

  test("does not move for someone who asks for less motion", async ({
    page,
  }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await openPlot(page);

    await page.getByRole("button", { name: "Hide signal list" }).click();

    expect(await duration(page)).toBe("0s");
  });

  test("does not slide in when the page opens", async ({ page }) => {
    await openPlot(page);

    expect(await duration(page)).toBe("0s");
  });
});

test.describe("how plots are laid out", () => {
  const box = async (locator: import("@playwright/test").Locator) => {
    const found = await locator.boundingBox();
    if (!found) throw new Error("not on screen");
    return found;
  };

  test("leave clear space between one plot's traces and the next plot's names", async ({
    page,
  }) => {
    await openPlot(page);

    const firstBody = await box(plots(page).nth(0).getByTestId("plot-body"));
    const secondNames = await box(plots(page).nth(1).locator("header"));

    expect(
      secondNames.y - (firstBody.y + firstBody.height),
    ).toBeGreaterThanOrEqual(16);
  });

  test("share the height there is when there are only a few", async ({
    page,
  }) => {
    await openPlot(page);
    for (let n = 0; n < 2; n++) {
      await plots(page)
        .last()
        .getByRole("button", { name: "Remove plot" })
        .click();
    }
    await expect(plots(page)).toHaveCount(2);

    const view = await box(traceView(page));
    const last = await box(plots(page).last());
    const body = await box(plots(page).first().getByTestId("plot-body"));

    // Two plots reach the bottom of the view, each taller than the least it may be.
    expect(last.y + last.height).toBeCloseTo(view.y + view.height, -1);
    expect(body.height).toBeGreaterThan(120);
  });

  test("keep their least height and scroll when there are many", async ({
    page,
  }) => {
    await openPlot(page);
    for (let n = 4; n < 10; n++) {
      await page.getByRole("button", { name: "Add plot" }).click();
      await signalOption(page, `synthetic/${n}`).click();
    }

    const body = await box(plots(page).first().getByTestId("plot-body"));
    const scrolls = await traceView(page).evaluate(
      (view) => view.scrollHeight > view.clientHeight,
    );

    expect([Math.round(body.height), scrolls]).toEqual([120, true]);
  });

  test("line readings up in columns when a plot's names take several rows", async ({
    page,
  }) => {
    await openPlot(page);
    for (const name of [
      "synthetic/5",
      "synthetic/12",
      "synthetic/19",
      "synthetic/20",
      "synthetic/21",
    ]) {
      await search(page).fill(name);
      await signalOption(page, name).click();
    }
    await search(page).fill("");
    const readouts = plots(page).first().getByTestId("plot-readout");
    await expect(readouts).toHaveCount(6);

    const lefts = await readouts.evaluateAll((all) =>
      all.map((node) => Math.round(node.getBoundingClientRect().left)),
    );
    const tops = await readouts.evaluateAll((all) =>
      all.map((node) => Math.round(node.getBoundingClientRect().top)),
    );

    // Several rows, and readings in as many places across as there are columns.
    expect(new Set(tops).size).toBeGreaterThan(1);
    expect(new Set(lefts).size).toBeLessThanOrEqual(6 / new Set(tops).size + 1);
    expect(new Set(lefts).size).toBeLessThan(6);
  });

  test("fold signals the engine does not have into one line", async ({
    page,
  }) => {
    await page.addInitScript(() => {
      localStorage.setItem(
        "disrupt.layout.v1",
        JSON.stringify({
          plots: [
            {
              id: "p",
              signals: [
                { name: "synthetic/0", slot: 0 },
                { name: "gone/a", slot: 1 },
                { name: "gone/b", slot: 2 },
              ],
              range: { mode: "auto" },
            },
          ],
          active: "p",
        }),
      );
    });
    await openPlot(page);

    await expect(
      plots(page).first().getByText("2 not available"),
    ).toBeVisible();
    await expect(plots(page).first().getByText("gone/a")).toHaveCount(0);
  });

  test("remove every signal the engine does not have in one go", async ({
    page,
  }) => {
    await page.addInitScript(() => {
      localStorage.setItem(
        "disrupt.layout.v1",
        JSON.stringify({
          plots: [
            {
              id: "p",
              signals: [
                { name: "synthetic/0", slot: 0 },
                { name: "gone/a", slot: 1 },
                { name: "gone/b", slot: 2 },
              ],
              range: { mode: "auto" },
            },
          ],
          active: "p",
        }),
      );
    });
    await openPlot(page);

    await page
      .getByRole("button", { name: "Remove 2 unavailable signals" })
      .click();

    await expect.poll(() => plotSignals(page)).toEqual([["synthetic/0"]]);
  });
});
