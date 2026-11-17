import { expect, test } from "@playwright/test";
import { columnCoverage, frameCount, openPlot, plots } from "./helpers";

test("the plots draw live data from the engine", async ({ page }, info) => {
  const pageErrors: string[] = [];
  page.on("pageerror", (error) => pageErrors.push(error.message));

  await page.goto("/#/timeline");

  // Connected to the engine, which shows the demo while no machine is asked for.
  await expect(page.getByTestId("machine")).toHaveAttribute(
    "data-state",
    "idle",
  );
  await expect.poll(() => frameCount(page)).toBeGreaterThan(30);

  const vertices = await page.getByTestId("hud-vertices").textContent();
  expect(Number(vertices?.replace(/\D/g, ""))).toBeGreaterThan(1_000);

  await page.screenshot({ path: info.outputPath("trace-panel.png") });
  expect(pageErrors).toEqual([]);
});

test("changing the time window keeps frames flowing", async ({ page }) => {
  await openPlot(page);

  await page.getByRole("button", { name: "1 min" }).click();
  const before = await frameCount(page);

  await expect.poll(() => frameCount(page)).toBeGreaterThan(before + 20);
});

// From a view with a hundred samples across it to one with hundreds per pixel.
for (const span of ["100 ms", "1 s", "10 s", "1 min", "5 min"]) {
  test(`a ${span} window draws an unbroken trace from edge to edge`, async ({
    page,
  }, info) => {
    await openPlot(page);

    await page.getByRole("button", { name: span }).click();
    const before = await frameCount(page);
    await expect.poll(() => frameCount(page)).toBeGreaterThan(before + 20);

    await page.screenshot({
      path: info.outputPath(`${span.replace(" ", "")}.png`),
    });
    expect(await columnCoverage(page, plots(page).first())).toBeGreaterThan(
      0.97,
    );
    expect(await columnCoverage(page, plots(page).nth(2))).toBeGreaterThan(
      0.97,
    );
  });
}
