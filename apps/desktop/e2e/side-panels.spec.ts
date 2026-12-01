import { expect, type Page, test } from "@playwright/test";
import { frameCount, plots } from "./helpers";

/**
 * Side panels never make a page scroll sideways, shut or open. A right-hand panel
 * floats over the page in a narrow window, and one that floated put away sat 16 px past
 * the window's right edge, so every page with one was 16 px wider than the window.
 */

/** What scrolls sideways: the page itself, or any part of it a person can scroll. */
function scrollingSideways(page: Page) {
  return page.evaluate(() => {
    const found: string[] = [];
    const whole = document.scrollingElement;
    if (whole && whole.scrollWidth > whole.clientWidth)
      found.push(`the page, ${whole.scrollWidth} px in ${whole.clientWidth}`);
    for (const element of document.querySelectorAll("body *")) {
      const { overflowX } = getComputedStyle(element);
      if (overflowX !== "auto" && overflowX !== "scroll") continue;
      if (element.scrollWidth > element.clientWidth)
        found.push(
          `${element.tagName.toLowerCase()}.${String(element.className).slice(0, 40)}, ${element.scrollWidth} px in ${element.clientWidth}`,
        );
    }
    return found;
  });
}

/** Waits for every transition on the page to finish, so the layout has settled. */
async function settled(page: Page) {
  await page.evaluate(() =>
    Promise.all(
      document.getAnimations().map((motion) => motion.finished.catch(() => {})),
    ),
  );
}

const measurement = (page: Page) =>
  page.getByRole("region", { name: "Measurement" });

/** Shift-drags across the first plot, which opens the Measurement panel. */
async function measure(page: Page) {
  const box = await plots(page).first().getByTestId("plot-body").boundingBox();
  if (!box) throw new Error("the plot is not on screen");
  await page.mouse.move(box.x + box.width * 0.2, box.y + box.height / 2);
  await page.keyboard.down("Shift");
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * 0.5, box.y + box.height / 2, {
    steps: 8,
  });
  await page.mouse.up();
  await page.keyboard.up("Shift");
  await expect(measurement(page)).toBeVisible();
}

for (const width of [1100, 1440]) {
  test.describe(`${width} px wide`, () => {
    test.use({ viewport: { width, height: 800 } });

    for (const route of ["machines", "agents", "recordings"]) {
      test(`the ${route} page does not scroll sideways`, async ({ page }) => {
        await page.goto(`/#/${route}`);
        await expect(page.getByRole("navigation").first()).toBeVisible();
        await settled(page);

        expect(await scrollingSideways(page)).toEqual([]);
      });
    }

    test("the timeline does not scroll sideways with its panels shut, or with Measurement open", async ({
      page,
    }) => {
      await page.goto("/#/timeline");
      await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
      await settled(page);
      expect(await scrollingSideways(page)).toEqual([]);

      await measure(page);
      await settled(page);
      expect(await scrollingSideways(page)).toEqual([]);

      await page.keyboard.press("Escape");
      await expect(measurement(page)).toBeHidden();
      await settled(page);
      expect(await scrollingSideways(page)).toEqual([]);
    });
  });
}
