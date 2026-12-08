import { expect, type Locator, type Page } from "@playwright/test";

/** How many frames the plots have received from the engine so far. */
export const frameCount = async (page: Page) =>
  Number(await page.getByTestId("hud-frames").textContent());

/** How many signals the last frame asked the engine for. */
export const signalsRequested = async (page: Page) =>
  Number(await page.getByTestId("hud-signals").textContent());

/**
 * The demo's timeline, with the engine's `?port=` query when one is given: the app
 * opens on its machines, and this goes straight to the plots.
 */
export const TIMELINE = "/#/timeline";

/**
 * How long a real viam-server is given to be connected to. A connection is two dials,
 * a session and a list of resources, each call given 2 s and tried again after a
 * failure; under the full suite's load the default 5 s was too short.
 */
export const CONNECTING = { timeout: 20_000 };

/** Opens the demo's plots and waits until they are drawing live data. */
export async function openPlot(page: Page) {
  await page.goto(TIMELINE);
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
}

/** The area holding the plots, which takes drags, scrolls and key presses. */
export const traceView = (page: Page) => page.getByTestId("trace-view");

/** Every plot on the page, top to bottom. */
export const plots = (page: Page) => page.getByTestId("plot");

/** The names of the signals each plot shows, top to bottom. */
export async function plotSignals(page: Page) {
  return plots(page).evaluateAll((all) =>
    all.map((plot) =>
      Array.from(
        plot.querySelectorAll('[data-testid="plot-signal"]'),
        (chip) => chip.textContent ?? "",
      ),
    ),
  );
}

/** One row of the signal list, by the signal's name. */
export const signalOption = (page: Page, name: string) =>
  page.getByRole("option", { name, exact: true });

/**
 * A snapshot of what the canvas has drawn behind one plot, with everything laid over
 * the canvas hidden, as a grid of pixels.
 */
async function plotPixels(page: Page, plot: Locator) {
  const canvas = page.getByTestId("trace-canvas");
  const body = plot.getByTestId("plot-body");
  const [canvasBox, bodyBox] = [
    await canvas.boundingBox(),
    await body.boundingBox(),
  ];
  if (!canvasBox || !bodyBox) throw new Error("the plot is not on screen");
  const png = await canvas.screenshot({
    // Labels and buttons sit above the canvas and would be mistaken for traces.
    style: '[data-testid="trace-view"] { visibility: hidden !important; }',
  });
  return {
    base64: png.toString("base64"),
    top: (bodyBox.y - canvasBox.y) / canvasBox.height,
    height: bodyBox.height / canvasBox.height,
  };
}

/**
 * The share of pixel columns behind `plot` that have a trace drawn in them. A trace
 * that runs unbroken from edge to edge scores close to 1.
 */
export async function columnCoverage(page: Page, plot: Locator) {
  return page.evaluate(
    async ({ base64, top, height }) => {
      const image = new Image();
      image.src = `data:image/png;base64,${base64}`;
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = image.width;
      canvas.height = image.height;
      const context = canvas.getContext("2d");
      if (!context) throw new Error("no 2D context");
      context.drawImage(image, 0, 0);

      const rows = Math.floor(height * image.height);
      const { data } = context.getImageData(
        0,
        Math.round(top * image.height),
        image.width,
        rows,
      );
      let drawn = 0;
      for (let x = 0; x < image.width; x++) {
        for (let y = 0; y < rows; y++) {
          const i = (y * image.width + x) * 4;
          // The surface is white and grid lines are nearly white; a trace is far from it.
          if (255 - Math.min(data[i], data[i + 1], data[i + 2]) > 60) {
            drawn++;
            break;
          }
        }
      }
      return drawn / image.width;
    },
    await plotPixels(page, plot),
  );
}

/**
 * How many pixels behind `plot` are close to the colour `hex`, as a share of the
 * plot's width: about 1 means a line of that colour one pixel thick right across.
 */
export async function colourAmount(page: Page, plot: Locator, hex: string) {
  return page.evaluate(
    async ({ base64, top, height, hex }) => {
      const image = new Image();
      image.src = `data:image/png;base64,${base64}`;
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = image.width;
      canvas.height = image.height;
      const context = canvas.getContext("2d");
      if (!context) throw new Error("no 2D context");
      context.drawImage(image, 0, 0);

      const wanted = [1, 3, 5].map((at) =>
        Number.parseInt(hex.slice(at, at + 2), 16),
      );
      const rows = Math.floor(height * image.height);
      const { data } = context.getImageData(
        0,
        Math.round(top * image.height),
        image.width,
        rows,
      );
      let close = 0;
      for (let i = 0; i < data.length; i += 4) {
        const distance =
          Math.abs(data[i] - wanted[0]) +
          Math.abs(data[i + 1] - wanted[1]) +
          Math.abs(data[i + 2] - wanted[2]);
        if (distance < 36) close++;
      }
      return close / image.width;
    },
    { ...(await plotPixels(page, plot)), hex },
  );
}

/**
 * The share of a pixel column of the canvas, `x` CSS pixels from the left of the
 * page, that is the colour of a grid line.
 */
export async function gridShare(page: Page, x: number) {
  const canvas = page.getByTestId("trace-canvas");
  const box = await canvas.boundingBox();
  if (!box) throw new Error("the canvas is not on screen");
  const png = await canvas.screenshot({
    style: '[data-testid="trace-view"] { visibility: hidden !important; }',
  });
  return page.evaluate(
    async ({ base64, across }) => {
      const image = new Image();
      image.src = `data:image/png;base64,${base64}`;
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = image.width;
      canvas.height = image.height;
      const context = canvas.getContext("2d");
      if (!context) throw new Error("no 2D context");
      context.drawImage(image, 0, 0);

      const column = Math.round(across * image.width);
      const { data } = context.getImageData(column, 0, 1, image.height);
      let grid = 0;
      for (let y = 0; y < image.height; y++) {
        const darkest = Math.min(data[y * 4], data[y * 4 + 1], data[y * 4 + 2]);
        // Fainter than any trace, but not the white of the surface.
        if (darkest < 250 && darkest > 215) grid++;
      }
      return grid / image.height;
    },
    { base64: png.toString("base64"), across: (x - box.x) / box.width },
  );
}

/** The Scene's strip of time, whose track runs over everything the engine holds. */
export const sceneTrack = (page: Page) => page.getByTestId("scene-track");

/**
 * Scrubs the Scene's strip of time to the moment `tNs`, by clicking its track where
 * that moment lies, and waits for the scene to show a moment past.
 */
export async function sceneAt(page: Page, tNs: bigint) {
  const track = sceneTrack(page);
  await expect(track).toHaveAttribute("data-newest-ns", /\d/);
  const oldest = BigInt((await track.getAttribute("data-oldest-ns")) ?? "0");
  const newest = BigInt((await track.getAttribute("data-newest-ns")) ?? "0");
  const box = await track.boundingBox();
  if (!box) throw new Error("no strip of time");
  const fraction = Number(tNs - oldest) / Number(newest - oldest);
  await track.click({
    position: {
      x: Math.min(Math.max(fraction, 0), 1) * box.width,
      y: box.height / 2,
    },
  });
  await expect(page.getByTestId("scene-moment")).toHaveAttribute(
    "data-live",
    "false",
  );
}

/** The row of the Scene's World tree called `name`. */
export const treeRow = (page: Page, name: string) =>
  page.getByTestId("scene-frames").getByRole("treeitem", { name, exact: true });

/** The row of the Scene's World tree for the frame called `name`. */
export const frameRow = (page: Page, name: string) =>
  page
    .getByTestId("scene-frames")
    .locator(`[role="treeitem"][data-id="f:${name}"]`);

/**
 * Chooses `name` in one of the app's dropdowns (shadcn's Select on Base UI), which has
 * no native `<select>` to `selectOption` on: opens it from its trigger and clicks the
 * option.
 */
export async function chooseIn(trigger: Locator, name: string) {
  await trigger.click();
  await trigger.page().getByRole("option", { name, exact: true }).click();
  await expect(trigger).toContainText(name);
}

/**
 * Chooses `name` in one of the app's comboboxes by typing it and taking the option.
 * Typed again if the list shuts before the option is taken: the find section's list of
 * signals has been seen to shut as the signals it offers are refreshed.
 */
export async function pickIn(input: Locator, name: string) {
  await expect(async () => {
    await input.fill(name);
    await input
      .page()
      .getByRole("option", { name, exact: true })
      .click({ timeout: 2_000 });
  }).toPass({ timeout: 15_000 });
  await expect(input).toHaveValue(name);
}

/**
 * The contrast between `fore` and the colours under it, `under` bottom first, as WCAG
 * reckons it: each colour is painted on a canvas so any CSS colour, translucent or in
 * any space, comes back as the sRGB the screen shows.
 */
export async function contrastOn(page: Page, fore: string, under: string[]) {
  return page.evaluate(
    ({ fore, under }) => {
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = 1;
      const ctx = canvas.getContext("2d");
      if (!ctx) throw new Error("no canvas");
      const shown = (layers: string[]) => {
        ctx.clearRect(0, 0, 1, 1);
        ctx.fillStyle = "#fff";
        ctx.fillRect(0, 0, 1, 1);
        for (const layer of layers) {
          ctx.fillStyle = layer;
          ctx.fillRect(0, 0, 1, 1);
        }
        const [r, g, b] = ctx.getImageData(0, 0, 1, 1).data;
        const lin = (c: number) => {
          const v = c / 255;
          return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
        };
        return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
      };
      const a = shown([...under, fore]);
      const b = shown(under);
      return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
    },
    { fore, under },
  );
}

export const css = (locator: Locator, property: string) =>
  locator.evaluate(
    (element, property) => getComputedStyle(element).getPropertyValue(property),
    property,
  );
