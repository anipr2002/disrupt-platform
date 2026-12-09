import { readFileSync } from "node:fs";
import { createServer as createHttpServer } from "node:http";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { addPanel, openRecording, PAGE, recording } from "./live-helpers";

/**
 * A recording in the app, through the engine of `playwright.live.config.ts`: twenty
 * seconds of `/demo/sine`, `/demo/cosine`, `/demo/array`, `/gps/fix` and `/scan` made
 * fresh for the run by `e2e/fixtures/make_recording.py`, whose docstring says what each
 * holds. Every test opens a copy of its own, so starts on an empty dashboard of its own.
 */

const SINE = "/demo/sine.data";
const COSINE = "/demo/cosine.data";

/** The recording's playback time, as the bar shows it, in seconds. */
async function shownSeconds(page: Page): Promise<number> {
  const text = await page.getByTestId("playback-time").textContent();
  return Number(text?.trim());
}

/**
 * What a Plot's legend reads under the pointer, by path: as in Foxglove, it says a value
 * only for the time under the pointer, unless asked for the values at the cursor. The
 * recording is shown whole, so the pointer goes to 16.6 s of its 20, where neither the
 * sine nor the cosine is near zero.
 */
async function readUnderPointer(page: Page): Promise<Record<string, string>> {
  await page.getByTestId("playback-track").focus();
  await page.keyboard.press("End");
  const body = page.getByTestId("plot-body");
  const box = await body.boundingBox();
  if (!box) throw new Error("the plot is not on screen");
  await page.mouse.move(box.x + box.width * 0.83, box.y + box.height / 2);
  const readouts = page.getByTestId("plot-readout");
  await expect(readouts.first()).toHaveText(/\d/, { timeout: 10_000 });
  return Object.fromEntries(
    await readouts.evaluateAll((all) =>
      all.map((r) => [r.getAttribute("data-path"), r.textContent?.trim()]),
    ),
  );
}

/** A number a plot reads: a sine's, between -1 and 1. */
const SINE_READING = /^-?[01]\.\d+$/;

/** Pauses playback and puts the cursor at the start. */
async function pauseAtStart(page: Page) {
  const play = page.getByTestId("play");
  if ((await play.getAttribute("aria-label")) === "Pause") await play.click();
  await expect(page.getByTestId("playback-bar")).toHaveAttribute(
    "data-playing",
    "false",
  );
  await page.getByTestId("playback-track").focus();
  await page.keyboard.press("Home");
  await expect.poll(() => shownSeconds(page)).toBe(0);
}

test("an empty dashboard offers panels made from the recording's topics", async ({
  page,
}) => {
  await openRecording(page, recording("suggestions"));

  await expect(page.getByText("Nothing here yet")).toBeVisible();
  const offered = page.getByTestId("dashboard-suggestion");
  await expect(offered).toHaveCount(4);
  expect(
    await offered.evaluateAll((all) =>
      all.map((b) => [b.getAttribute("data-type"), b.textContent]),
    ),
  ).toEqual([
    ["3D", "3D/scan"],
    ["map", "Map/gps/fix"],
    ["Plot", "Plot/demo/cosine, /demo/sine"],
    ["RawMessages", "Raw Messages/demo/array"],
  ]);
  await page.screenshot({ path: "test-results/live-suggestions.png" });
});

test("the source's bar and the playback bar carry the brand's indigo, the panels none", async ({
  page,
}) => {
  await openRecording(page, recording("brand-bars"));
  await expect(page.getByText("Nothing here yet")).toBeVisible();
  const look = (testId: string) =>
    page.getByTestId(testId).evaluate((element) => {
      const style = getComputedStyle(element);
      return { image: style.backgroundImage, colour: style.backgroundColor };
    });

  const bar = await look("source-bar");
  const playback = await look("playback-bar");

  expect(bar.image).toContain("linear-gradient");
  // A tint, not white and not left clear.
  expect(playback.colour).not.toMatch(
    /^rgba?\(255, 255, 255|rgba\(0, 0, 0, 0\)|transparent/,
  );
  expect(playback.image).toBe("none");
  await expect(page.getByTestId("brand-wash")).toHaveCount(0);
  await page.screenshot({ path: "test-results/live-brand-bars.png" });
});

test("the source's bar keeps the search in its middle and the assistant in sight, and the rest under its ⋯", async ({
  page,
}) => {
  await openRecording(page, recording("bar-calm"));
  const bar = page.getByTestId("source-bar");
  const search = bar.getByRole("button", { name: "Search or run" });
  await expect(search).toBeVisible();
  const barBox = await bar.boundingBox();
  const searchBox = await search.boundingBox();
  if (!barBox || !searchBox) throw new Error("the bar is not on screen");
  expect(
    Math.abs(searchBox.x + searchBox.width / 2 - (barBox.x + barBox.width / 2)),
  ).toBeLessThan(2);
  await expect(bar.getByTestId("assistant-toggle")).toHaveText(/Assistant/);

  // Nothing compared, no problems, no variables: none of them in the bar.
  for (const id of ["compare", "problems-toggle", "variables", "source-close"])
    await expect(bar.getByTestId(id)).toHaveCount(0);
  await page.getByTestId("source-more").click();
  await expect(page.getByRole("menuitem")).toHaveText([
    "Variables",
    "Compare with another recording",
    /^Problems/,
    "Close the recording",
  ]);
  await page.screenshot({ path: "test-results/source-bar-more.png" });

  // Compare, chosen there, comes into the bar while its popover is open, and goes
  // with it while nothing is compared.
  await page.getByTestId("source-more-compare").click();
  await expect(page.getByTestId("compare-popup")).toBeVisible();
  await expect(bar.getByTestId("compare")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("compare-popup")).toHaveCount(0);
  await expect(bar.getByTestId("compare")).toHaveCount(0);

  // Variables, chosen there, open their popover from where they would sit.
  await page.getByTestId("source-more").click();
  await page.getByTestId("source-more-variables").click();
  await expect(page.getByTestId("variables-list")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("variables-list")).toHaveCount(0);

  // A panel at rest shows only its data: its gear comes with the pointer. Of two,
  // the one added last holds the keyboard; the other is at rest.
  await addPanel(page, "Plot");
  await addPanel(page, "Plot");
  const rest = page.locator(
    '[data-testid="dashboard-stack"]:not([data-focused])',
  );
  await expect(rest).toHaveCount(1);
  const gear = rest.getByTestId("panel-settings-open");
  await page.mouse.move(barBox.x + barBox.width / 2, barBox.y - 20);
  await expect(gear).toHaveCSS("opacity", "0");
  const box = await rest.boundingBox();
  if (!box) throw new Error("no panel on screen");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await expect(gear).toHaveCSS("opacity", "1");
});

/**
 * A copy of the recording served over HTTP, each part of it taking `slowMs()` to
 * arrive, so an opening lasts long enough to see. It answers one range at a time, as S3
 * does, which the engine reads by.
 */
async function serveSlowly(name: string, slowMs: () => number) {
  const bytes = readFileSync(recording(name));
  const server = createHttpServer((request, response) => {
    setTimeout(() => {
      const range = /bytes=(\d+)-(\d*)/.exec(request.headers.range ?? "");
      const first = Number(range?.[1] ?? 0);
      const last = Math.min(
        Number(range?.[2] || bytes.length - 1),
        bytes.length - 1,
      );
      response.writeHead(range ? 206 : 200, {
        ...(range
          ? { "Content-Range": `bytes ${first}-${last}/${bytes.length}` }
          : {}),
        "Content-Length": last - first + 1,
        "Content-Type": "application/octet-stream",
      });
      response.end(
        request.method === "HEAD" ? undefined : bytes.subarray(first, last + 1),
      );
    }, slowMs());
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  if (!address || typeof address === "string") throw new Error("no port");
  return {
    url: `http://127.0.0.1:${address.port}/${name}.mcap`,
    close: () => new Promise<void>((resolve) => server.close(() => resolve())),
  };
}

test("a recording opens behind the logo, grey filling with colour, until its plot has read it", async ({
  page,
}) => {
  let slowMs = 0;
  const served = await serveSlowly("loader", () => slowMs);
  try {
    // Opened once, quickly, to give its dashboard a Plot.
    await openRecording(page, served.url);
    await page
      .locator('[data-testid="dashboard-suggestion"][data-type="Plot"]')
      .click();
    await expect(page.getByTestId("plot-readout")).toHaveCount(2);

    // Opened again from the home screen, slowly, with the Plot on its dashboard.
    await page.getByRole("link", { name: "Machines" }).click();
    await page.getByTestId("source-kind-files").click();
    await page.getByTestId("source-paths").fill(served.url);
    // What the screen showed, and whether a plot still said it was reading at the
    // moment it went: noted by the page itself, so no moment is missed.
    await page.evaluate(() => {
      const seen: string[] = [];
      let last = "gone";
      const note = () => {
        const loader = document.querySelector<HTMLElement>(
          '[data-testid="recording-loader"]',
        );
        const now = loader
          ? `${loader.dataset.phase}${loader.dataset.shown ? " shown" : ""}`
          : "gone";
        if (now === last) return;
        last = now;
        seen.push(
          now === "gone" && document.body.innerText.includes("reading…")
            ? "gone while a plot was reading"
            : now,
        );
      };
      Object.assign(window, { loaderSeen: seen });
      new MutationObserver(note).observe(document, {
        subtree: true,
        childList: true,
        attributes: true,
      });
    });
    slowMs = 300;
    await page.getByTestId("bridge-connect").click();

    const loader = page.getByTestId("recording-loader");
    // The logo and the word, a grey copy under one in colour that fills from the left.
    await expect(loader).toHaveAttribute("aria-label", "Opening loader.mcap");
    await expect(page.getByTestId("loader-grey")).toHaveCSS(
      "filter",
      "grayscale(1)",
    );
    // The mark and the word in each copy; hidden from screen readers, which hear the
    // screen's own name instead.
    await expect(page.getByTestId("loader-grey").locator("svg")).toHaveCount(2);
    await expect(page.getByTestId("loader-colour").locator("svg")).toHaveCount(
      2,
    );
    await expect(loader).toHaveCount(0, { timeout: 30_000 });
    const seen = await page.evaluate(
      () => (window as unknown as { loaderSeen: string[] }).loaderSeen,
    );
    expect(seen).toContain("opening shown");
    expect(seen).toContain("reading shown");
    expect(seen.at(-1)).toBe("gone");
    await expect(page.getByTestId("plot-readout")).toHaveCount(2);
  } finally {
    await served.close();
  }
});

test("the logo fills with colour from the left while a slow recording opens", async ({
  page,
}) => {
  const served = await serveSlowly("loader-picture", () => 1_000);
  try {
    // The suite asks for less motion; this test is about the motion itself.
    await page.emulateMedia({ reducedMotion: "no-preference" });
    await page.goto(PAGE);
    await page.getByTestId("source-kind-files").click();
    // Below the field, as a bridge's ways to start one are: where recordings can come
    // from, which in a browser is only a typed path.
    await expect(page.getByTestId("recording-drop")).toContainText(
      "Type where the recordings are",
    );
    await expect(page.getByTestId("choose-files")).toHaveCount(0);
    await page.screenshot({ path: "test-results/open-a-recording.png" });
    await page.getByTestId("source-paths").fill(served.url);
    await page.getByTestId("bridge-connect").click();
    await expect(page.getByTestId("recording-loader")).toHaveAttribute(
      "data-shown",
      "true",
    );
    // Part of the way: neither grey nor whole.
    const colour = page.getByTestId("loader-colour");
    await expect
      .poll(() =>
        colour.evaluate((element) => getComputedStyle(element).clipPath),
      )
      .toMatch(/^inset\(0(px)? [1-9]\d?(\.\d+)?%/);
    await expect(page.getByTestId("recording-loader")).toHaveCSS(
      "opacity",
      "1",
    );
    await page.screenshot({ path: "test-results/recording-loader.png" });
    await expect(page.getByTestId("recording-loader")).toHaveCount(0, {
      timeout: 30_000,
    });
  } finally {
    await served.close();
  }
});

test("a suggestion puts its one panel on the dashboard, showing its data", async ({
  page,
}) => {
  await openRecording(page, recording("suggestion-one"));

  await page
    .locator('[data-testid="dashboard-suggestion"][data-type="Plot"]')
    .click();
  await expect(page.getByTestId("dashboard-panel")).toHaveCount(1);
  await expect(page.getByTestId("dashboard-suggestions")).toHaveCount(0);
  const readouts = page.getByTestId("plot-readout");
  await expect(readouts).toHaveCount(2);
  expect(
    await readouts.evaluateAll((all) =>
      all.map((r) => r.getAttribute("data-path")),
    ),
  ).toEqual([COSINE, SINE]);
  const read = await readUnderPointer(page);
  expect(read[COSINE]).toMatch(SINE_READING);
  expect(read[SINE]).toMatch(SINE_READING);
});

/** Where a Plot's line at the cursor is, as a share of the plot's width. */
async function playheadAt(page: Page): Promise<number> {
  const head = page.getByTestId("plot-playhead");
  await expect(head).toBeVisible();
  const [line, body] = await Promise.all([
    head.boundingBox(),
    page.getByTestId("plot-body").boundingBox(),
  ]);
  if (!line || !body) throw new Error("the plot is not on screen");
  return (line.x - body.x) / body.width;
}

test("a Plot shows the whole recording, with a line at the cursor, and reads there", async ({
  page,
}) => {
  await openRecording(page, recording("plot-whole"));
  await page
    .locator('[data-testid="dashboard-suggestion"][data-type="Plot"]')
    .click();
  await expect(page.getByTestId("plot-readout")).toHaveCount(2);
  await pauseAtStart(page);

  // All twenty seconds, as Foxglove shows a recording: the cursor at the left edge,
  // then a quarter of the way along at 5 s, not at the right edge of a window ending
  // there.
  await expect.poll(() => playheadAt(page)).toBeLessThan(0.02);
  const track = page.getByTestId("playback-track");
  await track.focus();
  for (let i = 0; i < 10; i++) await page.keyboard.press("Alt+ArrowRight");
  await expect.poll(() => shownSeconds(page)).toBe(5);
  await expect.poll(() => playheadAt(page)).toBeGreaterThan(0.23);
  expect(await playheadAt(page)).toBeLessThan(0.27);

  // Away from the pointer the legend says nothing until asked for the values at the
  // moment shown; then it reads at the cursor, 5 s in: sin(2.5 pi) and cos(2.5 pi).
  await page.mouse.move(0, 0);
  const readouts = page.getByTestId("plot-readout");
  await expect(readouts.first()).toHaveText("");
  await page.getByTestId("panel-settings-open").click();
  await page
    .getByRole("switch", { name: "Values at the moment shown" })
    .click();
  await page.keyboard.press("Escape");
  const reads = async (path: string) =>
    Number(
      (
        await page
          .locator(`[data-testid="plot-readout"][data-path="${path}"]`)
          .textContent()
      )?.replace("−", "-") || Number.NaN,
    );
  await expect.poll(() => reads(SINE)).toBeCloseTo(1, 3);
  expect(await reads(COSINE)).toBeCloseTo(0, 3);
  await page.screenshot({ path: "test-results/live-plot-whole.png" });

  // Moved by hand it stays where it was put; double-click shows it whole again.
  const body = page.getByTestId("plot-body");
  await body.focus();
  await page.keyboard.press("+");
  const follow = page.getByRole("button", { name: "Show whole recording" });
  await expect(follow).toBeVisible();
  await body.dblclick();
  await expect(follow).toBeHidden();
  await expect.poll(() => playheadAt(page)).toBeGreaterThan(0.23);
  expect(await playheadAt(page)).toBeLessThan(0.27);
});

/**
 * Drags a topic from the list on the left to `to`, as a person does: press, move in
 * steps so the dashboard's own drag follows, let go.
 */
async function dragTopic(page: Page, topic: string, to: Locator) {
  const row = page.locator(`[data-testid="topic-row"][data-topic="${topic}"]`);
  const from = await row.boundingBox();
  const target = await to.boundingBox();
  if (!from || !target) throw new Error("not on screen");
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  const [x, y] = [target.x + target.width / 2, target.y + target.height / 2];
  await page.mouse.move(x - 40, y, { steps: 12 });
  await page.mouse.move(x, y, { steps: 4 });
  await page.mouse.up();
}

/** The list of topics on the left, open from the start. */
async function showTopics(page: Page) {
  await expect(page.getByRole("button", { name: "Hide topics" })).toBeVisible();
  await expect(page.getByTestId("bridge-topics")).toBeVisible();
}

test("a topic dragged onto an empty dashboard becomes the panel that suits it", async ({
  page,
}) => {
  await openRecording(page, recording("drag-empty"));
  await showTopics(page);

  await dragTopic(page, "/gps/fix", page.getByTestId("dashboard-grid"));
  await expect(page.getByTestId("dashboard-panel")).toHaveCount(1);
  await expect(page.getByTestId("map-panel")).toHaveCount(1);
  await expect(
    page.locator('[data-testid="map-topic"][data-topic="/gps/fix"]'),
  ).toBeVisible();
});

test("a topic of one number dragged onto a Plot is plotted beside what it had", async ({
  page,
}) => {
  await openRecording(page, recording("drag-plot"));
  await addPanel(page, "Plot");
  await page.getByTestId("path-step").filter({ hasText: SINE }).click();
  await expect(page.getByTestId("plot-readout")).toHaveCount(1);
  await showTopics(page);

  await dragTopic(page, "/demo/cosine", page.getByTestId("plot-body"));
  await expect(page.getByTestId("dashboard-panel")).toHaveCount(1);
  const readouts = page.getByTestId("plot-readout");
  await expect(readouts).toHaveCount(2);
  expect(
    await readouts.evaluateAll((all) =>
      all.map((r) => r.getAttribute("data-path")),
    ),
  ).toEqual([SINE, COSINE]);
  await page.screenshot({ path: "test-results/live-drag-plot.png" });
});

test("Add all puts every suggestion on the dashboard at once", async ({
  page,
}) => {
  await openRecording(page, recording("suggestion-all"));

  const all = page.getByTestId("dashboard-suggestions-all");
  await expect(all).toHaveText("Add all 4");
  await all.click();

  const panels = page.getByTestId("dashboard-panel");
  await expect(panels).toHaveCount(4);
  await expect(page.getByTestId("three-d-panel")).toHaveCount(1);
  await expect(page.getByTestId("map-panel")).toHaveCount(1);
  await expect(page.getByTestId("plot-panel")).toHaveCount(1);
  await expect(page.getByTestId("raw-messages")).toHaveCount(1);
  // Laid out together: four tiles, none of them covering another.
  const boxes = await panels.evaluateAll((all) =>
    all.map((p) => p.getBoundingClientRect().toJSON()),
  );
  for (const [i, a] of boxes.entries())
    for (const b of boxes.slice(i + 1))
      expect(
        a.right <= b.left + 1 ||
          b.right <= a.left + 1 ||
          a.bottom <= b.top + 1 ||
          b.bottom <= a.top + 1,
      ).toBe(true);
  await page.screenshot({ path: "test-results/live-suggestions-all.png" });
});

test("an empty Plot takes a path typed and kept with Enter", async ({
  page,
}) => {
  await openRecording(page, recording("path-keyboard"));
  await addPanel(page, "Plot");

  // Just added, so its field has the keyboard.
  const field = page.getByTestId("path-start").getByTestId("path-field");
  await expect(field).toBeFocused();
  await page.keyboard.type("/demo/si");
  const first = page.getByTestId("path-suggestion").first();
  await expect(first).toHaveText(new RegExp(`^${SINE}`));
  await expect(first).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Enter");

  await expect(page.getByTestId("path-start")).toHaveCount(0);
  await expect(page.getByTestId("plot-readout")).toHaveCount(1);
  expect(await readUnderPointer(page)).toEqual({
    [SINE]: expect.stringMatching(SINE_READING),
  });
});

test("an empty Plot takes a path from one of the chips under its field", async ({
  page,
}) => {
  await openRecording(page, recording("path-chip"));
  await addPanel(page, "Plot");

  const chip = page.getByTestId("path-step").filter({ hasText: SINE });
  await expect(chip).toHaveCount(1);
  await chip.click();

  await expect(page.getByTestId("path-start")).toHaveCount(0);
  await expect(page.getByTestId("plot-readout")).toHaveAttribute(
    "data-path",
    SINE,
  );
  await page.screenshot({ path: "test-results/live-path-chip.png" });
});

test("the playback bar's time keeps one width while it plays", async ({
  page,
}) => {
  await openRecording(page, recording("playback-width"));
  const time = page.getByTestId("playback-time");
  await pauseAtStart(page);

  const widthAt = async () => (await time.boundingBox())?.width ?? 0;
  const widths = new Set<number>([Math.round(await widthAt())]);
  const texts = new Set<string>();
  await page.getByTestId("play").click();
  await expect(page.getByTestId("playback-bar")).toHaveAttribute(
    "data-playing",
    "true",
  );
  // Through times of one digit and of two before the point.
  for (let i = 0; i < 12; i++) {
    texts.add((await time.textContent()) ?? "");
    widths.add(Math.round(await widthAt()));
    await page.waitForTimeout(1_000);
  }
  expect(texts.size).toBeGreaterThan(5);
  expect([...texts].some((t) => /^\d{2}\./.test(t.trim()))).toBe(true);
  expect(widths.size).toBe(1);
  await page.screenshot({ path: "test-results/live-playback.png" });
});

test("the playback bar steps a tenth of a second forward and back", async ({
  page,
}) => {
  await openRecording(page, recording("playback-step"));
  await pauseAtStart(page);

  await page.getByTestId("playback-forward").click();
  await expect.poll(() => shownSeconds(page)).toBeCloseTo(0.1, 3);
  await page.getByTestId("playback-forward").click();
  await expect.poll(() => shownSeconds(page)).toBeCloseTo(0.2, 3);
  await page.getByTestId("playback-back").click();
  await expect.poll(() => shownSeconds(page)).toBeCloseTo(0.1, 3);
  // And from the keyboard, Shift for a hundredth.
  await page.getByTestId("playback-track").focus();
  await page.keyboard.press("Shift+ArrowRight");
  await expect.poll(() => shownSeconds(page)).toBeCloseTo(0.11, 3);
});

test("the playback bar loops back to the start when looping", async ({
  page,
}) => {
  test.setTimeout(60_000);
  await openRecording(page, recording("playback-loop"));
  await pauseAtStart(page);

  const loop = page.getByTestId("playback-loop");
  await expect(loop).toHaveAttribute("aria-pressed", "false");
  await loop.click();
  await expect(loop).toHaveAttribute("aria-pressed", "true");

  // From a second before the end, played on past it.
  await page.getByTestId("playback-track").focus();
  await page.keyboard.press("End");
  await expect.poll(() => shownSeconds(page)).toBeCloseTo(20, 1);
  for (let i = 0; i < 2; i++) await page.keyboard.press("Alt+ArrowLeft");
  await page.getByTestId("play").click();
  await expect
    .poll(() => shownSeconds(page), { timeout: 10_000 })
    .toBeLessThan(5);
  await expect(page.getByTestId("playback-bar")).toHaveAttribute(
    "data-playing",
    "true",
  );
});

test("the playback bar's speed is chosen from its menu", async ({ page }) => {
  await openRecording(page, recording("playback-speed"));
  await pauseAtStart(page);

  const speed = page.getByTestId("playback-speed");
  await expect(speed).toHaveText("1×");
  await speed.click();
  await page.getByRole("option", { name: "5×", exact: true }).click();
  await expect(speed).toHaveText("5×");

  // Five seconds of the recording in about one.
  await page.getByTestId("play").click();
  await page.waitForTimeout(1_000);
  await page.getByTestId("play").click();
  expect(await shownSeconds(page)).toBeGreaterThan(3);
});

test("a Map shows the recording's fix where the cursor is", async ({
  page,
}) => {
  await openRecording(page, recording("map"));
  await addPanel(page, "map");
  await pauseAtStart(page);

  const row = page.locator('[data-testid="map-topic"][data-topic="/gps/fix"]');
  await expect(row).toBeVisible({ timeout: 10_000 });
  await expect(row.locator('[data-part="lat"]')).toHaveText(/^\s*37\.43000/);
  await expect(row.locator('[data-part="lon"]')).toHaveText(/^\s*-122\.17000/);

  // Padded to a fixed width, so nothing beside it moves as it changes.
  // Twenty seconds on, twenty metres north: 20 / 111,320 of a degree.
  await page.getByTestId("playback-track").focus();
  await page.keyboard.press("End");
  await expect(row.locator('[data-part="lat"]')).toHaveText(/^\s*37\.4301797/);
  await expect(row.locator('[data-part="lon"]')).toHaveText(/^\s*-122\.17000/);
  await page.screenshot({ path: "test-results/live-map.png" });
});

test("a 3D panel draws a recording with no transforms in its first message's frame", async ({
  page,
}) => {
  await openRecording(page, recording("three-d"));
  await page
    .locator('[data-testid="dashboard-suggestion"][data-type="3D"]')
    .click();

  const frame = page.getByTestId("three-d-display-frame");
  await expect(frame).toContainText("laser", { timeout: 10_000 });
  await expect(frame).toContainText("no transforms");
  await expect(page.getByTestId("three-d-waiting")).toHaveCount(0);
  await page.screenshot({ path: "test-results/live-three-d.png" });
});

/**
 * A Variable Slider renamed to `$i` and a Gauge of `/demo/array.values[$i]`, on a copy
 * of the recording named `name`, paused at its start; gives back the slider and the
 * Gauge's value.
 */
async function sliderAndGauge(page: Page, name: string) {
  await openRecording(page, recording(name));
  await pauseAtStart(page);

  await addPanel(page, "GlobalVariableSliderPanel");
  const named = page.getByTestId("variable-slider-name");
  await named.fill("i");
  await named.press("Enter");
  await expect(named).toHaveValue("i");
  await expect(page.getByTestId("variable-slider-value")).toHaveText("not set");

  await addPanel(page, "Gauge");
  const field = page
    .getByTestId("gauge")
    .getByTestId("path-start")
    .getByTestId("path-field");
  await field.fill("/demo/array.values[$i]");
  await field.press("Enter");
  return {
    slider: page.getByRole("slider", { name: "$i" }),
    value: page.getByTestId("gauge-value"),
  };
}

test("a Variable Slider changes what a $name path reads", async ({ page }) => {
  const { slider, value } = await sliderAndGauge(page, "slider");

  await slider.focus();
  await page.keyboard.press("Home");
  await expect(page.getByTestId("variable-slider-value")).toHaveText("0");
  await expect(value).toHaveText("10.000");
  await page.keyboard.press("ArrowRight");
  await expect(page.getByTestId("variable-slider-value")).toHaveText("1");
  await expect(value).toHaveText("20.000");
  await page.screenshot({ path: "test-results/live-slider.png" });
});

test("a Variable Slider counts every step pressed, however quickly", async ({
  page,
}) => {
  const { slider, value } = await sliderAndGauge(page, "slider-quick");
  await slider.focus();
  await page.keyboard.press("Home");
  await expect(value).toHaveText("10.000");

  // Three steps within one frame, as a key held down can send them.
  await slider.evaluate((element) => {
    for (let i = 0; i < 3; i++)
      element.dispatchEvent(
        new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }),
      );
  });
  await expect(page.getByTestId("variable-slider-value")).toHaveText("3");
  await expect(value).toHaveText("40.000");
});
