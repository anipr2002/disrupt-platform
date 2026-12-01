import { expect, type Page, test } from "@playwright/test";
import { frameCount } from "./helpers";

/**
 * The app around the pages: it opens on its machines, a sidebar leads everywhere, and
 * the place shown lives in the address. Against the demo engine's sine waves, with no
 * machine connected; what changes with one is in `machine.spec.ts`.
 */

const sidebar = (page: Page) =>
  page.getByRole("navigation", { name: "Places" });
const place = (page: Page, name: string) =>
  sidebar(page).getByRole("link", { name, exact: true });
const title = (page: Page, name: string) =>
  page.getByRole("heading", { name, level: 1 });
const machines = (page: Page) => page.getByRole("list", { name: "Machines" });

test.beforeEach(async ({ page }) => {
  await page.goto("/");
  // Nothing remembered: no machines known, no plots arranged.
  await page.evaluate(() => localStorage.clear());
  await page.reload();
});

test("opens on the machines, ready to type a ROS bridge's address", async ({
  page,
}) => {
  await expect(title(page, "Machines")).toBeVisible();
  await expect(place(page, "Machines")).toHaveAttribute("aria-current", "page");
  // Someone who has chosen nothing is offered a bridge, as most come from Foxglove.
  await expect(page.getByTestId("connect-bridge")).toHaveAttribute(
    "aria-checked",
    "true",
  );
  await expect(page.getByTestId("bridge-address")).toBeFocused();
  await expect(page.getByLabel("Machine address")).toHaveCount(0);
  // With nothing known, the demo is there to try the app on.
  await expect(machines(page).getByRole("listitem")).toHaveText([
    /^Demo signals\s*Made-up signals, to try the app on$/,
  ]);
  // No plots until a machine is opened.
  await expect(page.getByTestId("trace-view")).toHaveCount(0);
  await page.screenshot({ path: "test-results/home.png" });
});

test("opens on the way chosen last, after a reload", async ({ page }) => {
  await page.getByTestId("connect-viam").click();
  await expect(page.getByLabel("Machine address")).toBeFocused();

  await page.reload();

  await expect(page.getByTestId("connect-viam")).toHaveAttribute(
    "aria-checked",
    "true",
  );
  await expect(page.getByLabel("Machine address")).toBeFocused();
});

test("lists the app's areas, and no machine's pages while none is open", async ({
  page,
}) => {
  await expect(sidebar(page).getByRole("link")).toHaveText([
    "Machines",
    "Agents",
  ]);
  await expect(page.getByTestId("sidebar-machine")).toHaveCount(0);
});

test("opens the demo from the list, with its pages under its name", async ({
  page,
}) => {
  await machines(page)
    .getByRole("button", { name: /^Demo signals/ })
    .click();

  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
  await expect(page).toHaveURL(/#\/timeline$/);
  await expect(page.getByTestId("sidebar-machine")).toHaveText("Demo signals");
  await expect(place(page, "Timeline")).toHaveAttribute("aria-current", "page");
  await page.screenshot({ path: "test-results/demo-timeline.png" });
});

test("leaves nothing open on going home with no machine connected", async ({
  page,
}) => {
  await machines(page)
    .getByRole("button", { name: /^Demo signals/ })
    .click();
  await expect(place(page, "Timeline")).toBeVisible();

  await place(page, "Machines").click();

  await expect(title(page, "Machines")).toBeVisible();
  await expect(page.getByTestId("sidebar-machine")).toHaveCount(0);
});

/** The sidebar's width in pixels: 213 with names, 68 with only icons. */
const sidebarWidth = async (page: Page) =>
  (await sidebar(page).boundingBox())?.width ?? 0;

test("collapses the sidebar to its icons and keeps it so after a reload", async ({
  page,
}) => {
  await expect.poll(() => sidebarWidth(page)).toBeGreaterThan(150);
  await page.screenshot({ path: "test-results/sidebar-expanded.png" });

  await page.getByRole("button", { name: "Collapse sidebar" }).click();

  await expect.poll(() => sidebarWidth(page)).toBeLessThan(80);
  // Each place is still there, named for the keyboard and in a tooltip beside it.
  await place(page, "Machines").hover();
  await expect(page.getByTestId("tooltip")).toHaveText("Machines");
  await page.screenshot({ path: "test-results/sidebar-collapsed.png" });
  await place(page, "Agents").hover();
  await expect(page.getByTestId("tooltip")).toHaveText(
    "Agents · No agent connected",
  );

  await page.reload();

  await expect(title(page, "Machines")).toBeVisible();
  await expect.poll(() => sidebarWidth(page)).toBeLessThan(80);
  await expect(
    page.getByRole("button", { name: "Expand sidebar" }),
  ).toBeVisible();
});

/** The sidebar's width on every frame for `ms`, from before what `act` does. */
async function widthsWhile(page: Page, act: () => Promise<void>, ms = 600) {
  await page.evaluate((ms) => {
    const nav = document.querySelector('nav[aria-label="Places"]');
    const widths: number[] = [];
    const w = window as unknown as { widths: Promise<number[]> };
    w.widths = new Promise((resolve) => {
      const start = performance.now();
      const tick = () => {
        widths.push(nav?.getBoundingClientRect().width ?? 0);
        if (performance.now() - start < ms) requestAnimationFrame(tick);
        else resolve(widths);
      };
      tick();
    });
  }, ms);
  await act();
  return page.evaluate(
    () => (window as unknown as { widths: Promise<number[]> }).widths,
  );
}

const between = (widths: number[]) => widths.filter((w) => w > 72 && w < 209);

/** How a label's opacity is timed now: `delay/duration`. */
const fadeTiming = (page: Page, name: string) =>
  place(page, name)
    .getByText(name, { exact: true })
    .evaluate((label) => {
      const style = getComputedStyle(label);
      return `${style.transitionDelay}/${style.transitionDuration}`;
    });

test("morphs the sidebar when clicked, and changes it at once from the keyboard", async ({
  page,
}) => {
  // The suite asks for less motion; this test is about the motion itself.
  await page.emulateMedia({ reducedMotion: "no-preference" });
  const toggle = page.getByTestId("sidebar-toggle");
  const icon = page.getByTestId("sidebar-toggle-icon");
  await expect.poll(() => sidebarWidth(page)).toBeGreaterThan(209);
  await expect(icon).toHaveCSS("rotate", "none");

  // Clicked, the rail narrows over several frames, and the words go first and fast.
  const collapsing = await widthsWhile(page, () => toggle.click());
  expect(between(collapsing).length).toBeGreaterThan(2);
  expect(collapsing.at(-1)).toBe(68);
  expect(await fadeTiming(page, "Machines")).toBe("0s/0.1s");
  await expect(icon).toHaveCSS("rotate", "180deg");

  // Widening, the words wait for the width to arrive.
  const expanding = await widthsWhile(page, () => toggle.click());
  expect(between(expanding).length).toBeGreaterThan(2);
  expect(expanding.at(-1)).toBe(213);
  expect(await fadeTiming(page, "Machines")).toBe("0.15s/0.15s");

  // From the keyboard, nothing moves: one frame and it is there.
  const keyed = await widthsWhile(page, () => page.keyboard.press("["));
  expect(between(keyed)).toEqual([]);
  expect(keyed.at(-1)).toBe(68);

  // Nor does the saved choice on the first paint.
  await page.reload();
  await expect(title(page, "Machines")).toBeVisible();
  await expect(sidebar(page)).toHaveCSS("transition-duration", "0s");
  expect(await sidebarWidth(page)).toBe(68);
});

test("changes the sidebar at once for someone who asks for less motion", async ({
  page,
}) => {
  const widths = await widthsWhile(page, () =>
    page.getByTestId("sidebar-toggle").click(),
  );

  expect(between(widths)).toEqual([]);
  expect(widths.at(-1)).toBe(68);
});

test("collapses and expands the sidebar with [, but not while typing", async ({
  page,
}) => {
  await place(page, "Agents").click();
  await expect(title(page, "Agents")).toBeVisible();

  await page.keyboard.press("[");
  await expect.poll(() => sidebarWidth(page)).toBeLessThan(80);

  await page.keyboard.press("[");
  await expect.poll(() => sidebarWidth(page)).toBeGreaterThan(150);

  await place(page, "Machines").click();
  await expect(page.getByTestId("bridge-address")).toBeFocused();
  await page.keyboard.press("[");
  await expect(page.getByTestId("bridge-address")).toHaveValue(/\[$/);
  await expect.poll(() => sidebarWidth(page)).toBeGreaterThan(150);
});

test("shows only icons in a narrow window until the sidebar is expanded", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1100, height: 720 });
  await expect.poll(() => sidebarWidth(page)).toBeLessThan(80);

  await page.getByRole("button", { name: "Expand sidebar" }).click();

  await expect.poll(() => sidebarWidth(page)).toBeGreaterThan(150);
  await expect(place(page, "Agents")).toHaveText("Agents");
});

test("goes to an area from the sidebar", async ({ page }) => {
  await place(page, "Agents").click();

  await expect(title(page, "Agents")).toBeVisible();
  await expect(place(page, "Agents")).toHaveAttribute("aria-current", "page");
  await expect(page.getByLabel("Machine address")).toHaveCount(0);
});

test("comes back to the same place after a reload", async ({ page }) => {
  await place(page, "Agents").click();
  await expect(title(page, "Agents")).toBeVisible();

  await page.reload();

  await expect(title(page, "Agents")).toBeVisible();
});

test("goes back with the browser's back button", async ({ page }) => {
  await machines(page)
    .getByRole("button", { name: /^Demo signals/ })
    .click();
  await expect(place(page, "Timeline")).toBeVisible();

  await page.goBack();

  await expect(title(page, "Machines")).toBeVisible();
});

test("goes to a place clicked while it is still starting", async ({ page }) => {
  // The script that draws the app's pages is held back, so the page is still starting,
  // as on a busy computer, when the place is clicked.
  let release = () => {};
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route("**/_next/static/chunks/**/*.js", async (route) => {
    const response = await route.fetch();
    const body = await response.text();
    if (body.includes("disrupt.signal-list.v1")) await held;
    await route.fulfill({ response, body });
  });
  await page.reload({ waitUntil: "domcontentloaded" });
  // React has begun to start the app, so Next has read the address.
  await page.waitForFunction(() =>
    Object.keys(document).some((key) => key.startsWith("__reactContainer$")),
  );

  await place(page, "Agents").click();
  release();

  await expect(title(page, "Agents")).toBeVisible();
  await expect(page).toHaveURL(/#\/agents$/);
  // Scripts the dev server is still sending (its hot reload) would otherwise fail in
  // the route after the test ends, and be blamed on the next test in this worker.
  await page.unrouteAll({ behavior: "ignoreErrors" });
});

test("goes home from a place it does not know", async ({ page }) => {
  await page.goto("/#/nowhere");

  await expect(title(page, "Machines")).toBeVisible();
});

test("keeps the command palette in the same corner on every page", async ({
  page,
}) => {
  const palette = page.getByRole("button", { name: /^Search or run/ });
  const corner = async () => {
    const box = await palette.boundingBox();
    return box && { x: Math.round(box.x), y: Math.round(box.y) };
  };
  await expect(palette).toBeVisible();
  const atHome = await corner();

  await place(page, "Agents").click();
  await expect(title(page, "Agents")).toBeVisible();
  expect(await corner()).toEqual(atHome);

  await page.goto("/#/timeline");
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
  expect(await corner()).toEqual(atHome);
});
