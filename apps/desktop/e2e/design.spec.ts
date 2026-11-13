import { expect, test } from "@playwright/test";

// The mock-ups have nothing behind them, so all there is to check is that each one
// still renders. They are deleted as their screens are built for real.
const SCREENS = [
  ["connect", "Connect to a machine"],
  ["workspace", "Workspace"],
  ["control", "Control a component"],
  ["agent", "An agent at work"],
  ["charts", "Charts"],
  ["icons", "Icons"],
];

for (const [path, heading] of SCREENS) {
  test(`the ${path} mock-up renders`, async ({ page }, info) => {
    const pageErrors: string[] = [];
    page.on("pageerror", (error) => pageErrors.push(error.message));

    await page.goto(`/design/${path}`);

    await expect(page.getByRole("heading", { name: heading })).toBeAttached();
    await page.screenshot({
      path: info.outputPath(`${path}.png`),
      fullPage: true,
    });
    expect(pageErrors).toEqual([]);
  });
}

test("the index lists every mock-up", async ({ page }) => {
  await page.goto("/design");

  await expect(page.getByRole("link")).toHaveCount(SCREENS.length);
});

test("the charts mock-up shows all five kinds of chart", async ({ page }) => {
  await page.goto("/design/charts");

  await expect(page.locator("figure")).toHaveCount(5);
});

test.describe("the charts mock-up, laid out like the main reference", () => {
  test.use({ viewport: { width: 1600, height: 900 } });

  test("draws every chart across the full width of the window", async ({
    page,
  }) => {
    await page.goto("/design/charts");
    const bodies = page.getByTestId("chart-body");
    await expect(bodies).toHaveCount(5);

    const spans = await bodies.evaluateAll((all) =>
      all.map((body) => {
        const box = body.getBoundingClientRect();
        return [Math.round(box.left), Math.round(box.right)];
      }),
    );

    expect(spans).toEqual(Array(5).fill([0, 1600]));
  });

  test("keeps the titles in the centred column", async ({ page }) => {
    await page.goto("/design/charts");

    const lefts = await page
      .locator("figure h2")
      .evaluateAll((all) =>
        all.map((h) => Math.round(h.getBoundingClientRect().left)),
      );

    // A 64rem column with 2rem of padding, centred in 1600 pixels.
    expect(lefts).toEqual(Array(5).fill((1600 - 1024) / 2 + 32));
  });

  test("does not make the page scroll sideways", async ({ page }) => {
    await page.goto("/design/charts");

    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - window.innerWidth,
    );

    expect(overflow).toBe(0);
  });
});
