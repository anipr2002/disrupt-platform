import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import {
  CONNECTING,
  chooseIn,
  frameCount,
  pickIn,
  plots,
  signalOption,
} from "./helpers";

/**
 * Recording a real viam-server with fake components (`e2e/fixtures/`) and playing it
 * back, through an engine these tests have to themselves that records into a fresh
 * folder. The connection belongs to the engine, so the tests take turns.
 */

const MACHINE = "localhost:18080";
const ENGINE = { url: "ws://127.0.0.1:4784", token: "recordings" };

test.describe.configure({ mode: "serial" });

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

test.beforeEach(async ({ page }) => {
  await engine(async (link) => {
    await link.endRecording();
    await link.disconnectMachine();
  });
  await page.goto("/?port=4784&token=recordings&viam=1#/timeline");
  await page.evaluate(() => localStorage.clear());
  await page.reload();
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
});

test.afterAll(async () => {
  await engine(async (link) => {
    await link.endRecording();
    await link.disconnectMachine();
  });
});

/** The sidebar's way to the recordings, which also says whether one is going. */
const recordingsButton = (page: Page) => page.getByTestId("recordings");
const recordingsHeading = (page: Page) =>
  page.getByRole("heading", { name: "Recordings", level: 1 });
const machineButton = (page: Page) => page.getByTestId("machine");

async function connect(page: Page) {
  await machineButton(page).click();
  await page.getByLabel("Machine address").fill(MACHINE);
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
  await page.keyboard.press("Escape");
  // Recording starts on the engine's next tick after it connects.
  await expect(recordingsButton(page)).toHaveAttribute(
    "data-recording",
    "auto",
  );
}

/** Goes to the recordings, unless they are already shown. */
async function openRecordings(page: Page) {
  if ((await recordingsButton(page).getAttribute("aria-current")) !== "page") {
    await recordingsButton(page).click();
  }
  await expect(recordingsHeading(page)).toBeVisible();
}

/** Records by hand for a moment, under `name`, and ends it. */
async function recordFor(page: Page, name: string) {
  await openRecordings(page);
  await page.getByLabel("Name of the recording").fill(name);
  await page.getByRole("button", { name: "Record", exact: true }).click();
  await expect(recordingsButton(page)).toHaveAttribute(
    "data-recording",
    "named",
  );
  // Long enough for several readings of every component to be written.
  await page.waitForTimeout(1500);
  await openRecordings(page);
  await page.getByRole("button", { name: "End recording" }).click();
  await expect(recordingsButton(page)).not.toHaveAttribute(
    "data-recording",
    "named",
  );
}

test("says a machine is being recorded once it is connected", async ({
  page,
}) => {
  await expect(recordingsButton(page)).toHaveAttribute(
    "data-recording",
    "none",
  );

  await connect(page);
  await openRecordings(page);

  await expect(
    page.getByText(`Everything from ${MACHINE} is being recorded.`, {
      exact: false,
    }),
  ).toBeVisible();
});

test("counts how long a recording by hand has run", async ({ page }) => {
  await connect(page);
  await openRecordings(page);
  await page.getByLabel("Name of the recording").fill("clock check");
  await page.getByRole("button", { name: "Record", exact: true }).click();

  const clock = page.getByTestId("recording-clock");
  await expect(clock).toHaveText(/^0:00:0\d$/);
  await expect(clock).not.toHaveText("0:00:00", { timeout: 3000 });
});

test("lists a recording by hand under its name once it ends", async ({
  page,
}) => {
  await connect(page);

  await recordFor(page, "bench run");

  const row = page
    .getByTestId("recording")
    .filter({ hasText: "bench run" })
    .first();
  await expect(row).toContainText(MACHINE);
  await expect(row.getByRole("button", { name: /^Keep/ })).toHaveCount(0);
  await expect(row).toContainText("Kept");
  // Listed under the day it began, with how many that day has and their size.
  const today = page.getByRole("region", { name: "Today" });
  await expect(
    today.getByTestId("recording").filter({ hasText: "bench run" }),
  ).toHaveCount(1);
  await expect(today).toContainText(/\d+ recordings? · [\d.]+ (kB|MB|GB)/);
  // One line, cut short, however long the folder's path.
  const folder = await page.getByTestId("recordings-folder").boundingBox();
  expect(folder?.height).toBeLessThan(20);
  await page.screenshot({ path: "test-results/recordings-page.png" });
});

test("records by hand from beside the plots", async ({ page }) => {
  await connect(page);
  const header = page.locator("header");

  await header.getByRole("button", { name: "Record", exact: true }).click();

  await expect(recordingsButton(page)).toHaveAttribute(
    "data-recording",
    "named",
  );
  await expect(page.getByTestId("trace-view")).toBeVisible();
  await page.waitForTimeout(1000);
  await header.getByRole("button", { name: "End recording" }).click();
  await expect(recordingsButton(page)).toHaveAttribute(
    "data-recording",
    "auto",
  );
  await openRecordings(page);
  // Named for when it started, and kept.
  const made = page
    .getByTestId("recording")
    .filter({ hasNotText: "Recording now" })
    .filter({ hasText: /^Recording/ });
  await expect(made.first()).toBeVisible();
  await expect(made.first().getByRole("button", { name: /^Keep/ })).toHaveCount(
    0,
  );
});

test("plays a recording back in place of the live view, and goes back", async ({
  page,
}) => {
  await connect(page);
  await recordFor(page, "playback run");

  await page
    .getByRole("button", { name: "Play back playback run" })
    .first()
    .click();

  const bar = page.getByTestId("playback");
  await expect(bar).toContainText("Playing back");
  await expect(bar).toContainText("playback run");
  // The recorded signals are listed and plotted.
  await page
    .getByRole("searchbox", { name: "Search signals" })
    .fill("motor1/position");
  await expect(signalOption(page, "motor1/position")).toBeVisible();
  await page.getByRole("searchbox", { name: "Search signals" }).fill("");
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
  await expect(
    page.getByRole("button", { name: "End", exact: true }),
  ).toBeVisible();
  // The past cannot be driven: the machine's other pages wait for live.
  await expect(
    page.getByRole("navigation", { name: "Places" }).getByRole("link", {
      name: "Control",
    }),
  ).toHaveCount(0);
  await page.screenshot({ path: "test-results/recording-playback.png" });

  await page.getByRole("button", { name: "Back to live" }).click();

  await expect(bar).toHaveCount(0);
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
});

test("shows the logo at work while a recording opens", async ({ page }) => {
  await connect(page);
  await recordFor(page, "opening run");
  // The recording's own link is reached but never answers, so it stays opening.
  await page.routeWebSocket(/recording=/, () => {});

  await page
    .getByRole("button", { name: "Play back opening run" })
    .first()
    .click();

  const waiting = page.getByTestId("waiting");
  await expect(waiting).toContainText("Opening opening run");
  await expect(waiting.getByTestId("brand-mark")).toHaveAttribute(
    "data-working",
    "true",
  );
  await page.screenshot({ path: "test-results/recording-opening.png" });
  await page.unrouteAll();
});

test("keeps the recording being made, and carries on recording", async ({
  page,
}) => {
  await connect(page);
  await openRecordings(page);
  const now = page
    .getByTestId("recording")
    .filter({ hasText: "Recording now" });
  await expect(now).toHaveCount(1);

  await now.getByRole("button", { name: /^Keep/ }).click();

  // The kept one is finished and listed with how long it ran; a new one carries on.
  await expect(now).toHaveCount(1);
  const finished = page
    .getByTestId("recording")
    .filter({ hasNotText: "Recording now" })
    .filter({ hasText: MACHINE });
  await expect(finished.first()).toBeVisible();
  await expect(
    finished.first().getByRole("button", { name: /^Keep/ }),
  ).toHaveCount(0);
});

/** Runs the palette item that `typed` picks first, once it is `expected`. */
async function runFromPalette(page: Page, typed: string, expected: string) {
  await page.keyboard.press("Meta+k");
  const palette = page.getByRole("dialog", { name: "Search or run" });
  await expect(palette.getByRole("combobox")).toBeFocused();
  await page.keyboard.type(typed);
  await expect(palette.getByRole("option", { selected: true })).toContainText(
    expected,
  );
  await page.keyboard.press("Enter");
}

test("opens the recordings from the command palette", async ({ page }) => {
  await runFromPalette(page, "recordings", "Go to Recordings");

  await expect(recordingsHeading(page)).toBeVisible();
});

test("goes back to live from the command palette", async ({ page }) => {
  await connect(page);
  await recordFor(page, "palette run");
  await page
    .getByRole("button", { name: "Play back palette run" })
    .first()
    .click();
  await expect(page.getByTestId("playback")).toBeVisible();

  await runFromPalette(page, "back to live", "Back to live");

  await expect(page.getByTestId("playback")).toHaveCount(0);
  await expect(machineButton(page)).toHaveAttribute(
    "data-state",
    "connected",
    CONNECTING,
  );
});

/** The episodes over the stretch of time on screen, along the top of the time axis. */
const episodeMarks = (page: Page) => page.getByTestId("episode-marks");
const measurement = (page: Page) =>
  page.getByRole("region", { name: "Measurement" });

/** Shift-drags across the first plot from one fraction of its width to another. */
async function measureAcross(page: Page, from: number, to: number) {
  const box = await plots(page).first().getByTestId("plot-body").boundingBox();
  if (!box) throw new Error("the plot is not on screen");
  const y = box.y + box.height / 2;
  await page.mouse.move(box.x + box.width * from, y);
  await page.keyboard.down("Shift");
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * to, y, { steps: 8 });
  await page.mouse.up();
  await page.keyboard.up("Shift");
}

/** Connects and waits until the machine's own plots have a few seconds on them. */
async function connectAndPlot(page: Page) {
  await connect(page);
  // The machine's signals, not the demo's the page opened on. Searched for, since the
  // list draws only the rows in view, and where this one falls depends on the order
  // the machine's readings first arrived in.
  const search = page.getByRole("searchbox", { name: "Search signals" });
  await search.fill("motor1/position");
  await expect(signalOption(page, "motor1/position")).toBeVisible();
  await search.fill("");
  await expect(plots(page).first()).toBeVisible();
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
  await page.waitForTimeout(2500);
}

test.describe("episodes", () => {
  test("marks a measured stretch as an episode, names it, and deletes it", async ({
    page,
  }) => {
    await connectAndPlot(page);

    await measureAcross(page, 0.75, 0.9);
    await measurement(page)
      .getByRole("button", { name: "Mark episode" })
      .click();

    // Named by its number until the operator names it, and drawn over its stretch.
    const name = measurement(page).getByLabel("Name of the episode");
    await expect(name).toHaveValue(/^Episode \d+$/);
    const numbered = await name.inputValue();
    const mark = episodeMarks(page).getByRole("button", {
      name: `Go to ${numbered}`,
    });
    await expect(mark).toBeVisible();
    await expect(mark).toHaveAttribute("data-selected", "true");

    await name.fill("stall at 40 rpm");
    await name.press("Enter");

    const renamed = episodeMarks(page).getByRole("button", {
      name: "Go to stall at 40 rpm",
    });
    await expect(renamed).toBeVisible();
    // As long as the stretch that was measured: about 15% of the plot's width.
    const [bar, plot] = await Promise.all([
      renamed.boundingBox(),
      plots(page).first().getByTestId("plot-body").boundingBox(),
    ]);
    expect((bar?.width ?? 0) / (plot?.width ?? 1)).toBeGreaterThan(0.05);
    await page.screenshot({ path: "test-results/episode-marked.png" });

    await measurement(page)
      .getByRole("button", { name: "Delete episode" })
      .click();

    await expect(renamed).toHaveCount(0);
    await expect(
      measurement(page).getByRole("button", { name: "Mark episode" }),
    ).toBeVisible();
  });

  test("writes a note on an episode, which stays with it and shows in the recordings", async ({
    page,
  }) => {
    await connectAndPlot(page);
    await measureAcross(page, 0.7, 0.85);
    await measurement(page)
      .getByRole("button", { name: "Mark episode" })
      .click();
    await measurement(page).getByLabel("Name of the episode").fill("overshoot");
    await measurement(page).getByLabel("Name of the episode").press("Enter");

    const note = measurement(page).getByLabel("Note on the episode");
    await note.fill("  kd 0.05\nload 2 kg  ");
    await note.press("ControlOrMeta+Enter");
    // The engine's trimmed note, once it has kept it.
    await expect(note).toHaveValue("kd 0.05\nload 2 kg");
    // Escape gives back what was kept, and leaves the measurement open.
    await note.fill("not kept");
    await note.press("Escape");
    await expect(note).toHaveValue("kd 0.05\nload 2 kg");
    // The operator's own episode says nothing of who marked it.
    await expect(measurement(page).getByTestId("episode-by")).toHaveCount(0);
    await page.screenshot({ path: "test-results/episode-note.png" });

    // Gone to again, it still has its note.
    await measurement(page)
      .getByRole("button", { name: "End measurement" })
      .click();
    await expect(measurement(page)).toBeHidden();
    // The view follows live data again, so the mark slides left and never holds still
    // for Playwright's check that it has stopped moving. A person clicks it as it goes.
    await episodeMarks(page)
      .getByRole("button", { name: "Go to overshoot" })
      .click({ force: true });
    await expect(
      measurement(page).getByLabel("Note on the episode"),
    ).toHaveValue("kd 0.05\nload 2 kg");

    await engine((link) => link.disconnectMachine());
    await openRecordings(page);
    const row = page
      .getByTestId("recording")
      .filter({ has: page.getByRole("button", { name: /^1 episode in/ }) })
      .first();
    await row.getByRole("button", { name: /^1 episode in/ }).click();
    await expect(
      row.getByRole("button", { name: "Play back overshoot" }),
    ).toContainText("kd 0.05");
  });

  test("keeps a note being written when the name's answer comes in meanwhile", async ({
    page,
  }) => {
    // The engine's answer to the name is held back until the note is half written, as
    // a busy engine's can be; every other message passes as it is.
    let answerTheName = () => {};
    const nameAnswered = new Promise<void>((done) => {
      answerTheName = done;
    });
    await page.routeWebSocket(/:4784/, (socket) => {
      const server = socket.connectToServer();
      const renames = new Set<number>();
      const asked = (message: string) => {
        try {
          return JSON.parse(message) as { type?: string; id?: number };
        } catch {
          return {};
        }
      };
      socket.onMessage((message) => {
        if (typeof message === "string") {
          const request = asked(message);
          if (request.type === "rename_episode" && request.id !== undefined)
            renames.add(request.id);
        }
        server.send(message);
      });
      server.onMessage((message) => {
        const id = typeof message === "string" ? asked(message).id : undefined;
        if (id !== undefined && renames.has(id))
          void nameAnswered.then(() => socket.send(message));
        else socket.send(message);
      });
    });
    await page.reload();
    await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
    await connectAndPlot(page);
    await measureAcross(page, 0.7, 0.85);
    await measurement(page)
      .getByRole("button", { name: "Mark episode" })
      .click();
    const name = measurement(page).getByLabel("Name of the episode");
    await expect(name).toHaveValue(/^Episode \d+$/);
    await name.fill("slow answer");
    await name.press("Enter");

    const note = measurement(page).getByLabel("Note on the episode");
    await note.fill("kd 0.05");
    answerTheName();
    // The name's answer is in: the mark has its new name.
    await expect(
      episodeMarks(page).getByRole("button", { name: "Go to slow answer" }),
    ).toBeVisible();
    // What is being written stays, and is kept when the note is left.
    await expect(note).toHaveValue("kd 0.05");
    await note.press("ControlOrMeta+Enter");
    await expect(note).toHaveValue("kd 0.05");
    // And the engine has it.
    await expect
      .poll(async () => {
        const kept = await engine((link) =>
          link.episodes({
            t0Ns: 0n,
            t1Ns: BigInt(Date.now() + 60_000) * 1_000_000n,
          }),
        );
        return kept.episodes.find((e) => e.name === "slow answer")?.note;
      })
      .toBe("kd 0.05");
    await page.unrouteAll({ behavior: "ignoreErrors" });
  });

  test("begins an episode from the command palette and ends it from the header", async ({
    page,
  }) => {
    await connectAndPlot(page);
    const header = page.locator("header");
    await expect(
      header.getByRole("button", { name: "End episode" }),
    ).toHaveCount(0);

    await runFromPalette(page, "begin episode", "Begin episode");

    // Open, and growing with the plots, until it is ended.
    const end = header.getByRole("button", { name: "End episode" });
    await expect(end).toBeVisible();
    const open = episodeMarks(page).locator("[data-open]");
    await expect(open).toBeVisible();
    const early = (await open.boundingBox())?.width ?? 0;
    await page.waitForTimeout(1500);
    expect((await open.boundingBox())?.width ?? 0).toBeGreaterThan(early);
    await page.screenshot({ path: "test-results/episode-open.png" });

    await end.click();

    await expect(end).toHaveCount(0);
    await expect(open).toHaveCount(0);
    await expect(
      episodeMarks(page).getByRole("button", { name: /^Go to Episode \d+$/ }),
    ).toHaveCount(1);
  });

  test("goes to an episode when its mark is pressed", async ({ page }) => {
    await connectAndPlot(page);
    const marked = await engine(async (link) => {
      const nowNs = BigInt(Date.now()) * 1_000_000n;
      return link.markEpisode({
        name: "pressed",
        t0Ns: nowNs - 2_000_000_000n,
        t1Ns: nowNs - 1_000_000_000n,
      });
    });

    const mark = episodeMarks(page).getByRole("button", {
      name: "Go to pressed",
    });
    await expect(mark).toBeVisible();
    // Stepped back in time, so the mark stays put under the pointer.
    await page.getByTestId("trace-view").focus();
    await page.keyboard.press("ArrowLeft");
    await mark.click();

    // The view stops following and shows the whole episode, measured.
    await expect(
      page.getByRole("button", { name: "Live", exact: true }),
    ).toHaveAttribute("aria-pressed", "false");
    await expect(
      measurement(page).getByLabel("Name of the episode"),
    ).toHaveValue("pressed");
    const band = page.getByTestId("measure-band");
    await expect(band).toHaveAttribute("data-t0-ns", String(marked.t0Ns));
    await expect(band).toHaveAttribute("data-t1-ns", String(marked.t1Ns));
    await expect(page.getByTestId("measure-duration")).toHaveText("1.00000 s");
  });

  test("lists a recording's episodes, and plays it back from one", async ({
    page,
  }) => {
    await connectAndPlot(page);
    const marked = await engine(async (link) => {
      const nowNs = BigInt(Date.now()) * 1_000_000n;
      const episode = await link.markEpisode({
        name: "grasp attempt",
        t0Ns: nowNs - 2_000_000_000n,
        t1Ns: nowNs - 500_000_000n,
      });
      // Its recording finishes once the machine is let go of.
      await link.disconnectMachine();
      return episode;
    });
    await expect(recordingsButton(page)).toHaveAttribute(
      "data-recording",
      "none",
    );
    await openRecordings(page);

    const row = page
      .getByTestId("recording")
      .filter({ has: page.getByRole("button", { name: /^1 episode in/ }) })
      .first();
    await row.getByRole("button", { name: /^1 episode in/ }).click();
    const listed = row.getByRole("button", {
      name: "Play back grasp attempt",
    });
    await expect(listed).toContainText("1.5 s");
    await page.screenshot({ path: "test-results/recordings-episodes.png" });
    await listed.click();

    // The recording opens on the episode: measured, selected, and not at its end.
    await expect(page.getByTestId("playback")).toContainText("Playing back");
    await expect(
      measurement(page).getByLabel("Name of the episode"),
    ).toHaveValue("grasp attempt");
    const band = page.getByTestId("measure-band");
    await expect(band).toHaveAttribute("data-t0-ns", String(marked.t0Ns));
    await expect(band).toHaveAttribute("data-t1-ns", String(marked.t1Ns));
    await expect(
      episodeMarks(page).getByRole("button", { name: "Go to grasp attempt" }),
    ).toHaveAttribute("data-selected", "true");
    await expect(
      page.getByRole("button", { name: "End", exact: true }),
    ).toHaveAttribute("aria-pressed", "false");
    await page.screenshot({ path: "test-results/episode-playback.png" });
  });

  test("marks an episode in a recording while it is played back", async ({
    page,
  }) => {
    await connectAndPlot(page);
    await recordFor(page, "episode run");
    await page
      .getByRole("button", { name: "Play back episode run" })
      .first()
      .click();
    await expect(page.getByTestId("playback")).toContainText("Playing back");
    await expect(plots(page).first()).toBeVisible();
    await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
    // The loading screen covers the page until it has lifted.
    await expect(page.getByTestId("recording-loader")).toHaveCount(0, {
      timeout: 30_000,
    });

    await measureAcross(page, 0.8, 0.95);
    await measurement(page)
      .getByRole("button", { name: "Mark episode" })
      .click();

    await expect(
      measurement(page).getByLabel("Name of the episode"),
    ).toHaveValue(/^Episode \d+$/);
    await page.getByRole("button", { name: "Back to live" }).click();
    await openRecordings(page);
    await expect(
      page
        .getByTestId("recording")
        .filter({ hasText: "episode run" })
        .first()
        .getByRole("button", { name: /^1 episode in/ }),
    ).toBeVisible();
  });

  test("offers no episodes on the demo robot, which is not recorded", async ({
    page,
  }) => {
    await measureAcross(page, 0.3, 0.6);

    await expect(measurement(page)).toBeVisible();
    await expect(
      measurement(page).getByRole("button", { name: "Mark episode" }),
    ).toHaveCount(0);
    await page.keyboard.press("Meta+k");
    const palette = page.getByRole("dialog", { name: "Search or run" });
    await page.keyboard.type("episode");
    await expect(palette.getByRole("option", { name: /episode/i })).toHaveCount(
      0,
    );
  });
});

test.describe("finding in recordings", () => {
  const SIGNAL = "motor1/position";
  const findSection = (page: Page) => page.getByTestId("find-recordings");

  /**
   * Records the machine for a few seconds and lets go of it, which finishes the file.
   * The signal searched is taken out of the plots first if it is in one: which four
   * signals are plotted to begin with depends on the order the machine gave them in.
   */
  async function recordAndFinish(page: Page) {
    await connectAndPlot(page);
    const plotted = page.getByRole("button", {
      name: `Remove ${SIGNAL} from this plot`,
    });
    if ((await plotted.count()) > 0) await plotted.first().click();
    await expect(plotted).toHaveCount(0);
    await engine((link) => link.disconnectMachine());
    await expect(recordingsButton(page)).toHaveAttribute(
      "data-recording",
      "none",
    );
    await openRecordings(page);
  }

  async function find(page: Page, side: "above" | "below", value: string) {
    const section = findSection(page);
    await pickIn(section.getByLabel("Signal to look in"), SIGNAL);
    await chooseIn(section.getByLabel("Side of the value"), side);
    await section.getByLabel("Value", { exact: true }).fill(value);
    await section.getByLabel("Value", { exact: true }).press("Enter");
  }

  test("finds where a signal was below a value, and plays the recording back from there", async ({
    page,
  }) => {
    await recordAndFinish(page);
    // A fake motor's position never comes near this, so each recording is one stretch.
    await find(page, "below", "1000000");

    await expect(page.getByTestId("find-summary")).toContainText(
      /\d+ stretch(es)? in \d+ recordings?, of \d+ searched\./,
    );
    const expected = await engine(async (link) => {
      const found = await link.find({
        signal: SIGNAL,
        side: "below",
        value: 1_000_000,
      });
      return found.recordings[0].stretches[0];
    });
    // The newest recording comes first: the one this test made.
    const newest = page.getByTestId("found-recording").first();
    const stretch = newest.getByRole("button", { name: /^Play back / });
    await expect(stretch).toHaveCount(1);
    await expect(stretch).toContainText(/lowest\s*-?\d/);
    await page.screenshot({ path: "test-results/recordings-find.png" });
    await stretch.click();

    // The recording opens on the stretch found: measured, ready to mark as an episode.
    await expect(page.getByTestId("playback")).toContainText("Playing back");
    const band = page.getByTestId("measure-band");
    await expect(band).toHaveAttribute("data-t0-ns", String(expected.t0Ns));
    await expect(band).toHaveAttribute("data-t1-ns", String(expected.t1Ns));
    await expect(
      measurement(page).getByRole("button", { name: "Mark episode" }),
    ).toBeVisible();
    // The signal searched gets a plot at the top, though none held it before.
    await expect(plots(page).first()).toContainText(SIGNAL);
    await page.screenshot({ path: "test-results/find-playback.png" });

    // What was found is still there on coming back, to play the next one from.
    await openRecordings(page);
    await expect(page.getByTestId("find-summary")).toContainText("searched.");
    await expect(
      findSection(page).getByLabel("Value", { exact: true }),
    ).toHaveValue("1000000");
  });

  test("says so when the signal never went there", async ({ page }) => {
    await recordAndFinish(page);

    await find(page, "above", "1000000");

    await expect(page.getByTestId("find-summary")).toContainText(
      /Never above 1000000 .*in the \d+ recordings? searched\./,
    );
    await expect(page.getByTestId("found-recording")).toHaveCount(0);
  });

  test("asks for a number when the value is not one", async ({ page }) => {
    await recordAndFinish(page);

    await find(page, "above", "fast");

    await expect(findSection(page).getByRole("alert")).toHaveText(
      "Type a number to compare with.",
    );
    await expect(page.getByTestId("find-summary")).toHaveCount(0);
  });
});

test.describe("a camera beside the plots", () => {
  const cameraButton = (page: Page) =>
    page.getByRole("button", { name: "Camera", exact: true });
  const strip = (page: Page) => page.getByTestId("camera-panel");
  const picture = (page: Page) => page.getByTestId("camera-panel-picture");

  /** Points at a fraction of the way across the first plot. */
  async function pointAt(page: Page, across: number) {
    const box = await plots(page)
      .first()
      .getByTestId("plot-body")
      .boundingBox();
    if (!box) throw new Error("the plot is not on screen");
    await page.mouse.move(box.x + box.width * across, box.y + box.height / 2);
  }

  /** The moment the strip shows, and when the picture on it was taken. */
  async function shown(page: Page) {
    const [moment, taken] = await Promise.all([
      picture(page).getAttribute("data-moment"),
      picture(page).getAttribute("data-t-ns"),
    ]);
    return {
      atNs: moment?.startsWith("at|") ? BigInt(moment.slice(3)) : null,
      takenNs: taken ? BigInt(taken) : null,
    };
  }

  test("shows the camera live while the plots follow, and what it saw under the pointer", async ({
    page,
  }) => {
    await connectAndPlot(page);

    await cameraButton(page).click();

    await expect(strip(page)).toBeVisible();
    await expect(picture(page)).toHaveAttribute("data-moment", "live");
    await expect(picture(page)).toHaveAttribute("data-t-ns", /^\d+$/);
    await expect(strip(page).getByText("Live", { exact: true })).toBeVisible();
    // What was shown live is kept, to look back at.
    await page.waitForTimeout(1500);

    await pointAt(page, 0.97);

    await expect(picture(page)).toHaveAttribute("data-moment", /^at\|\d+$/);
    await expect(strip(page).getByText("Live", { exact: true })).toBeHidden();
    await expect
      .poll(async () => {
        const { atNs, takenNs } = await shown(page);
        return atNs !== null && takenNs !== null && takenNs <= atNs;
      })
      .toBe(true);
    await expect(page.getByTestId("camera-missing")).toHaveCount(0);
    await page.screenshot({ path: "test-results/camera-live.png" });

    // Before the machine was connected to, no picture was taken.
    await pointAt(page, 0.02);

    await expect(page.getByTestId("camera-missing")).toHaveText(
      "No picture cam1 took by then is kept: pictures are kept from connecting, the newest 128 MB.",
    );
    await expect(picture(page)).toHaveAttribute("data-missing", "");
  });

  test("shows what a camera saw in a recording played back, in step with the pointer", async ({
    page,
  }) => {
    await connectAndPlot(page);
    await cameraButton(page).click();
    await expect(picture(page)).toHaveAttribute("data-t-ns", /^\d+$/);
    const header = page.locator("header");
    await header.getByRole("button", { name: "Record", exact: true }).click();
    await expect(recordingsButton(page)).toHaveAttribute(
      "data-recording",
      "named",
    );
    // The pictures shown while it records go into the recording.
    await page.waitForTimeout(2000);
    await header.getByRole("button", { name: "End recording" }).click();
    await expect(recordingsButton(page)).toHaveAttribute(
      "data-recording",
      "auto",
    );
    await openRecordings(page);
    await page
      .getByTestId("recording")
      .filter({ hasNotText: "Recording now" })
      .filter({ hasText: /^Recording/ })
      .first()
      .getByRole("button", { name: /^Play back/ })
      .click();
    await expect(page.getByTestId("playback")).toContainText("Playing back");

    await cameraButton(page).click();

    // Played back to its end, the camera shows its last moment, never live.
    await expect(picture(page)).toHaveAttribute("data-moment", /^at\|\d+$/);
    await expect(picture(page)).toHaveAttribute("data-t-ns", /^\d+$/);
    await expect(strip(page).getByText("Live", { exact: true })).toBeHidden();
    const atEnd = await shown(page);

    // Under the pointer a second before the end, an earlier picture.
    await pointAt(page, 0.9);
    await expect
      .poll(async () => {
        const { atNs, takenNs } = await shown(page);
        return (
          atNs !== null &&
          takenNs !== null &&
          takenNs <= atNs &&
          takenNs < (atEnd.takenNs ?? 0n)
        );
      })
      .toBe(true);
    await page.screenshot({ path: "test-results/camera-playback.png" });

    // Before the recording began, there is no picture.
    await pointAt(page, 0.02);
    await expect(page.getByTestId("camera-missing")).toHaveText(
      "Cam1 had taken no picture by then.",
    );
  });

  test("offers no camera on the demo robot, which has none", async ({
    page,
  }) => {
    await expect(page.getByTestId("trace-view")).toBeVisible();

    await expect(cameraButton(page)).toHaveCount(0);
  });
});

test.describe("alerts", () => {
  const SIGNAL = "motor1/position";
  const findSection = (page: Page) => page.getByTestId("find-recordings");
  const alertRows = (page: Page) => page.getByTestId("alert");

  // An alert is kept with its machine and can only be listed while that machine is
  // connected, so each one set is remembered and deleted by its number afterwards:
  // one left behind would mark an episode in every later test that connects.
  let set: number[] = [];
  test.afterEach(async () => {
    await engine(async (link) => {
      for (const alert of set) {
        await link.deleteAlert(alert).catch(() => {});
      }
    });
    set = [];
  });

  async function watch(page: Page, side: "above" | "below", value: string) {
    const section = findSection(page);
    await pickIn(section.getByLabel("Signal to look in"), SIGNAL);
    await chooseIn(section.getByLabel("Side of the value"), side);
    await section.getByLabel("Value", { exact: true }).fill(value);
    await section.getByRole("button", { name: "Watch", exact: true }).click();
    await expect(alertRows(page)).toHaveCount(1);
    set = (await engine((link) => link.alerts())).map((alert) => alert.alert);
  }

  test("watches a signal, says when it is past the value, and marks an episode of it", async ({
    page,
  }) => {
    await connectAndPlot(page);
    await openRecordings(page);

    // A fake motor's position never comes near this, so the alert trips at once.
    await watch(page, "below", "1000000");

    const row = alertRows(page);
    await expect(row).toHaveCount(1);
    await expect(row).toContainText(`${SIGNAL} below 1000000`);
    await expect(row).toHaveAttribute("data-tripped", "true");
    await expect(row).toContainText(/Past it since \d\d:\d\d:\d\d/);
    await page.screenshot({ path: "test-results/alert-tripped.png" });

    // Letting go of the machine ends the stretch under way, which is marked. Found by
    // its file, since earlier tests leave other recordings with one episode.
    const file = (await engine((link) => link.recording())).auto?.file;
    expect(file).toBeTruthy();
    await engine((link) => link.disconnectMachine());
    await expect(recordingsButton(page)).toHaveAttribute(
      "data-recording",
      "none",
    );
    const recording = page.locator(
      `[data-testid="recording"][data-file="${file}"]`,
    );
    await recording.getByRole("button", { name: /^1 episode in/ }).click();
    await expect(
      recording.getByRole("button", {
        name: new RegExp(`^Play back ${SIGNAL} below 1000000`),
      }),
    ).toBeVisible();
    await page.screenshot({ path: "test-results/alert-episode.png" });
  });

  test("stops watching when the alert is deleted", async ({ page }) => {
    await connectAndPlot(page);
    await openRecordings(page);
    await watch(page, "above", "1000000");
    const row = alertRows(page);
    await expect(row).toContainText("Marks an episode each time");
    await expect(row).toHaveAttribute("data-tripped", "false");

    await row.getByRole("button", { name: /^Stop watching / }).click();

    await expect(alertRows(page)).toHaveCount(0);
    expect(await engine((link) => link.alerts())).toEqual([]);
  });

  test("offers no watching with no machine connected", async ({ page }) => {
    await connectAndPlot(page);
    await engine((link) => link.disconnectMachine());
    await expect(recordingsButton(page)).toHaveAttribute(
      "data-recording",
      "none",
    );
    await openRecordings(page);

    await expect(
      findSection(page).getByLabel("Signal to look in"),
    ).toBeVisible();
    await expect(
      findSection(page).getByRole("button", { name: "Watch", exact: true }),
    ).toHaveCount(0);
  });
});
