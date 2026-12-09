import { expect, type Page, test } from "@playwright/test";

/**
 * Button labels that change with state morph through torph (`MorphLabel`), after a
 * click and never after a key press. Tried on the Connect button beside the machine
 * address, which says "Run" once the address is a configuration file.
 */

const address = (page: Page) => page.getByLabel("Machine address");
const reach = (page: Page) =>
  page
    .locator("form")
    .filter({ has: address(page) })
    .getByRole("button");
const runningAnimations = (page: Page) =>
  reach(page).evaluate(
    (button) =>
      // torph holds finished animations at their end, so only those playing count.
      button
        .getAnimations({ subtree: true })
        .filter((animation) => animation.playState === "running").length,
  );

test.beforeEach(async ({ page }) => {
  await page.goto("/?viam=1");
  await page.getByTestId("connect-viam").click();
  await expect(address(page)).toBeFocused();
});

test.describe("with motion", () => {
  // The suite asks for less motion (playwright.config.ts); these tests are of the motion.
  test.use({ contextOptions: { reducedMotion: "no-preference" } });

  test("morphs the label when it changes after a click", async ({ page }) => {
    await expect(reach(page)).toHaveAccessibleName("Connect");
    const form = page.locator("form").filter({ has: address(page) });
    await form.screenshot({ path: "test-results/morph-label-connect.png" });
    // Fills without pressing a key, so the click above is the last input.
    await address(page).fill("./robot.json");

    expect(await runningAnimations(page)).toBeGreaterThan(0);
    await expect(reach(page)).toHaveAccessibleName("Run");
    await expect(
      page.getByRole("button", { name: "Run", exact: true }),
    ).toBeVisible();
    await expect.poll(() => runningAnimations(page)).toBe(0);
    await form.screenshot({ path: "test-results/morph-label-run.png" });
  });

  test("changes the label at once when a key changed it", async ({ page }) => {
    await address(page).pressSequentially("./robot.json");

    await expect(reach(page)).toHaveAccessibleName("Run");
    expect(await runningAnimations(page)).toBe(0);
  });
});

test("shows the label as plain text for someone who asks for less motion", async ({
  page,
}) => {
  await address(page).fill("./robot.json");

  await expect(reach(page)).toHaveAccessibleName("Run");
  expect(await runningAnimations(page)).toBe(0);
  await expect(reach(page).locator("span")).toHaveCount(1);
  await expect(reach(page)).toHaveText("Run");
});
