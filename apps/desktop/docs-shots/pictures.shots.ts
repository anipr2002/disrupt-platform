import { execFileSync } from "node:child_process";
import { once } from "node:events";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { createConnection, type Socket } from "node:net";
import { userInfo } from "node:os";
import path from "node:path";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { frameCount, plots, signalOption } from "../e2e/helpers";
import { DataLink } from "../src/lib/datalink/client";
import {
  AGENT_SOCKET,
  ENGINE_PORT,
  ENGINE_TOKEN,
  OUT,
  ROBOTS_FOLDER,
  ROOT,
} from "./folders";

/**
 * Takes the pictures the user documentation shows, from the real UI on a machine made
 * with simulated parts. Each test leaves the engine as the next one expects it: the
 * demo first, then one machine, `bench-arm`, kept open until the tuning machine takes
 * its place at the end.
 */

const PAGE = `/?port=${ENGINE_PORT}&token=${ENGINE_TOKEN}`;
const ENGINE = { url: `ws://127.0.0.1:${ENGINE_PORT}`, token: ENGINE_TOKEN };
const BENCH = "bench-arm";
const REPO = path.resolve(__dirname, "../../..");
const MODULE = path.join(REPO, "target/robot-module/disrupt-robot");

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

/**
 * What a picture must not show, and what the desktop app shows in its place: this
 * run's folders stand in for the app's data folder, and whoever runs the script is
 * not part of the documentation.
 */
const APP_DATA = "~/Library/Application Support/dev.disrupt.desktop";
const STAND_INS: [string, string][] = [
  [`/private${ROBOTS_FOLDER}`, "~/robots"],
  [ROBOTS_FOLDER, "~/robots"],
  [`/private${ROOT}`, APP_DATA],
  [ROOT, APP_DATA],
  // The same length, so a terminal's columns stay in line.
  [userInfo().username, "developer".slice(0, userInfo().username.length)],
];

/** Rewrites what is on the page now with the stand-ins, just before a picture. */
async function tidy(page: Page) {
  await page.evaluate((pairs) => {
    const clean = (text: string) =>
      pairs.reduce((all, [from, to]) => all.split(from).join(to), text);
    const walker = document.createTreeWalker(document.body, 4);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const text = node.nodeValue ?? "";
      const cleaned = clean(text);
      if (cleaned !== text) node.nodeValue = cleaned;
    }
    for (const field of document.querySelectorAll("input, textarea")) {
      const box = field as HTMLInputElement | HTMLTextAreaElement;
      const cleaned = clean(box.value);
      if (cleaned !== box.value) box.value = cleaned;
    }
  }, STAND_INS);
}

/** Saves a picture of the page, or of one part of it, once motion has ended. */
async function shot(
  page: Page,
  name: string,
  part: Locator | Page | { height: number } = page,
) {
  // Longer than any transition in the app, which are all under 200 ms.
  await page.waitForTimeout(400);
  await tidy(page);
  const options = {
    path: path.join(OUT, `${name}.png`),
    // The dev server's own badge is not part of the app.
    style: "nextjs-portal { display: none !important; }",
  };
  if ("height" in part) {
    // Only the top of the page, where the rest would be empty.
    const width = page.viewportSize()?.width ?? 1440;
    await page.screenshot({
      ...options,
      clip: { x: 0, y: 0, width, height: part.height },
    });
  } else {
    await part.screenshot(options);
  }
}

const machineButton = (page: Page) => page.getByTestId("machine");
const place = (page: Page, name: string) =>
  page
    .getByRole("navigation", { name: "Places" })
    .getByRole("link", { name, exact: true });
const controls = (page: Page) => page.getByTestId("controls");
const said = (page: Page) => page.getByTestId("control-said");
const field = (page: Page, name: string) =>
  controls(page).getByRole("textbox", { name, exact: true });
const measurement = (page: Page) =>
  page.getByRole("region", { name: "Measurement" });

/** Opens the page with `bench-arm` open, which the engine keeps running between tests. */
async function openBench(page: Page) {
  await page.goto(PAGE);
  await page
    .getByRole("list", { name: "Machines" })
    .getByRole("button", { name: new RegExp(`^${BENCH}`) })
    .click();
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected", {
    timeout: 30_000,
  });
  await expect(page).toHaveURL(/#\/timeline$/);
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
}

/** Replaces the plots with one per group of signals. */
async function arrange(page: Page, groups: string[][]) {
  while ((await plots(page).count()) > 0) {
    await plots(page).first().hover();
    await plots(page)
      .first()
      .getByRole("button", { name: "Remove plot" })
      .click({ force: true });
  }
  const search = page.getByRole("searchbox", { name: "Search signals" });
  for (const group of groups) {
    await page.getByRole("button", { name: "Add plot" }).click();
    for (const name of group) {
      await search.fill(name);
      await signalOption(page, name).click();
    }
  }
  await search.fill("");
  await search.blur();
}

const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));

/** The plots the pictures of `bench-arm` show. */
const BENCH_PLOTS = [["motor-1/power"], ["motor-1/position"], ["arm-1/joint0"]];

/**
 * Moves `bench-arm` about for a few seconds, so its plots have something on them:
 * viam-server's fake parts hold still until told otherwise.
 */
async function stir() {
  await engine(async (link) => {
    await link.control("motor-1", { do: "motor_power", power: 0.5 });
    await pause(1200);
    await link.control("arm-1", { do: "arm_joints", positions: [45] });
    await link.control("motor-1", { do: "motor_power", power: -0.3 });
    await pause(1200);
    await link.control("motor-1", {
      do: "motor_go_for",
      rpm: 600,
      revolutions: 2,
    });
    await link.control("arm-1", { do: "arm_joints", positions: [10] });
    await pause(900);
    await link.control("motor-1", { do: "motor_power", power: 0.2 });
    await pause(900);
  });
}

/** Shift-drags across the first plot, between two shares of its width. */
async function measure(page: Page, from: number, to: number) {
  const box = await plots(page).first().getByTestId("plot-body").boundingBox();
  if (!box) throw new Error("no plot to measure on");
  const y = box.y + box.height / 2;
  await page.mouse.move(box.x + box.width * from, y);
  await page.keyboard.down("Shift");
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * to, y, { steps: 8 });
  await page.mouse.up();
  await page.keyboard.up("Shift");
  await expect(measurement(page)).toBeVisible();
}

/** An agent speaking MCP to the engine's socket, as `disrupt mcp` passes it on. */
class Agent {
  private buffer = "";
  private nextId = 1;
  private readonly waiting = new Map<number, (reply: unknown) => void>();

  private constructor(private readonly socket: Socket) {
    socket.setEncoding("utf8");
    socket.on("data", (chunk: string) => {
      this.buffer += chunk;
      let end = this.buffer.indexOf("\n");
      while (end >= 0) {
        const message = JSON.parse(this.buffer.slice(0, end)) as {
          id?: number;
        };
        this.buffer = this.buffer.slice(end + 1);
        if (message.id !== undefined) {
          this.waiting.get(message.id)?.(message);
          this.waiting.delete(message.id);
        }
        end = this.buffer.indexOf("\n");
      }
    });
  }

  static async connect(): Promise<Agent> {
    const socket = createConnection(AGENT_SOCKET);
    await once(socket, "connect");
    const agent = new Agent(socket);
    await agent.request("initialize", {
      protocolVersion: "2025-06-18",
      capabilities: {},
      clientInfo: { name: "claude-code", title: "Claude Code", version: "1" },
    });
    socket.write(
      `${JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" })}\n`,
    );
    return agent;
  }

  private request(method: string, params: object): Promise<unknown> {
    const id = this.nextId++;
    return new Promise((resolve) => {
      this.waiting.set(id, resolve);
      this.socket.write(
        `${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`,
      );
    });
  }

  call(tool: string, args: object = {}): Promise<unknown> {
    return this.request("tools/call", { name: tool, arguments: args });
  }

  close(): void {
    this.socket.end();
  }
}

test("the demo's timeline, a measurement and the profile", async ({ page }) => {
  await page.goto(`${PAGE}#/timeline`);
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
  const names = (await engine((link) => link.catalog())).signals.map(
    (signal) => signal.name,
  );
  const some = (pattern: RegExp, count: number) =>
    names.filter((name) => pattern.test(name)).slice(0, count);

  await arrange(page, [
    some(/arm\/joint\d\/position$/, 3),
    some(/arm\/joint\d\/velocity$/, 3),
    some(/arm\/joint\d\/current$/, 3),
    some(/^base\/[a-z]+\/velocity$/, 2),
  ]);
  await page.mouse.move(0, 0);
  await shot(page, "timeline");

  await measure(page, 0.45, 0.8);
  await shot(page, "timeline-measure");
  await page.keyboard.press("Escape");

  await page.getByRole("button", { name: "Profile", exact: true }).click();
  await page.mouse.move(0, 0);
  await shot(page, "timeline-profile");
});

test("a new machine, and the machines", async ({ page }) => {
  await page.goto(PAGE);
  await page.getByRole("button", { name: "New machine" }).click();
  const form = page.getByRole("form", { name: "New machine" });
  await form.getByLabel("Name").fill(BENCH);
  await shot(page, "new-machine", { height: 440 });
  await form.getByRole("button", { name: "Create and open" }).click();
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected", {
    timeout: 30_000,
  });

  await engine(async (link) => {
    await link.newMachine("gantry-rig", "none");
    await link.newMachine("conveyor-cell", "simulated");
  });
  await place(page, "Machines").click();
  await expect(
    page.getByRole("list", { name: "Machines" }).getByText("gantry-rig"),
  ).toBeVisible();
  await shot(page, "machines", { height: 440 });
});

test("controls for an arm, a camera and a motor, and the palette", async ({
  page,
}) => {
  await openBench(page);
  await arrange(page, BENCH_PLOTS);
  await stir();
  await place(page, "Control").click();
  const parts = page.getByRole("list", { name: "Components to control" });

  await parts.getByText("arm-1", { exact: true }).click();
  const joint0 = field(page, "Joint 0");
  await expect(joint0).not.toHaveValue("");
  await joint0.fill(String(Number(await joint0.inputValue()) + 30));
  await page.getByRole("button", { name: "Move joints" }).click();
  await expect(said(page)).toContainText("finished after");
  await shot(page, "control-arm");

  await parts.getByText("camera-1", { exact: true }).click();
  await expect(page.getByTestId("camera-line")).toHaveText(/px/);
  await shot(page, "control-camera");

  await parts.getByText("motor-1", { exact: true }).click();
  await controls(page)
    .getByRole("group", { name: "What to do" })
    .getByText("Turn", { exact: true })
    .click();
  await field(page, "Turns").fill("3");
  await field(page, "Speed").fill("600");
  await page.getByRole("button", { name: "Turn", exact: true }).click();
  await expect(said(page)).toContainText("GoFor finished after");
  await shot(page, "control-motor");

  await page.keyboard.press("Meta+k");
  const palette = page.getByRole("dialog", { name: "Search or run" });
  await expect(palette.getByRole("combobox")).toBeFocused();
  await page.keyboard.type("motor");
  await shot(page, "command-palette");
  await page.keyboard.press("Escape");
});

test("the configuration, an earlier version, and the log beside the plots", async ({
  page,
}) => {
  await openBench(page);
  await arrange(page, BENCH_PLOTS);
  await stir();
  await place(page, "Configure").click();
  const panel = page.getByRole("complementary", { name: "Configuration" });
  await expect(panel.getByLabel("Configuration file")).not.toHaveValue("");
  await shot(page, "configure");

  await panel.getByRole("button", { name: "Add component" }).click();
  const form = panel.getByRole("form", { name: "Add component" });
  await form.getByLabel("Kind").selectOption("servo");
  await form.getByLabel("Name").fill("wrist-servo");
  await shot(page, "configure-add");
  await form.getByRole("button", { name: "Add", exact: true }).click();
  await panel.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByTestId("config-said")).toContainText("Saved");

  await panel.getByText("History", { exact: true }).click();
  await expect(
    panel.getByRole("list", { name: "Versions" }).getByRole("button").first(),
  ).toBeVisible();
  await expect(panel.getByTestId("version-diff")).toBeVisible();
  await shot(page, "configure-history");

  // viam-server has just logged taking the new configuration, so the log has
  // entries in the same stretch as what the plots show.
  await stir();
  await place(page, "Timeline").click();
  await page.getByRole("button", { name: "1 min", exact: true }).click();
  await page.getByRole("button", { name: "Log", exact: true }).click();
  await expect(
    page
      .getByRole("list", { name: "Log entries" })
      .getByRole("listitem")
      .first(),
  ).toBeVisible();
  await page.mouse.move(0, 0);
  await shot(page, "timeline-log");
});

test("the log, the shell and how to connect", async ({ page }) => {
  await openBench(page);
  await arrange(page, BENCH_PLOTS);
  await place(page, "Logs").click();
  await expect(
    page
      .getByRole("list", { name: "Log entries" })
      .getByRole("listitem")
      .first(),
  ).toBeVisible();
  // Narrowed to what viam-server built: its network checks, which it also logs,
  // name the addresses of whoever runs this.
  await page.getByLabel("Search the log").fill("resource");
  await expect(page.getByTestId("logs-count")).toContainText("match");
  await shot(page, "logs");

  await place(page, "Connect").click();
  await expect(
    page.getByRole("heading", { name: "Connect", level: 1 }),
  ).toBeVisible();
  await shot(page, "connect");

  await place(page, "Timeline").click();
  await page.getByRole("button", { name: "Shell", exact: true }).click();
  const drawer = page.getByRole("region", { name: "Shell" });
  await expect(drawer).toBeVisible();
  const add = drawer.getByRole("button", { name: "Add the shell service" });
  await shot(page, "shell-none");
  await add.click();
  const screen = page.getByTestId("terminal").locator(".xterm-rows");
  await expect(screen).toContainText("❯", { timeout: 30_000 });
  await stir();
  for (const line of ["cd /etc", "clear", "uname -sm", "date -u"]) {
    await page.keyboard.type(line);
    await page.keyboard.press("Enter");
    await page.waitForTimeout(600);
  }
  await expect(screen).toContainText("Darwin");
  await shot(page, "shell");
  await drawer.getByRole("button", { name: "End shell" }).click();
});

test("an agent asking, the record of its calls, and the rules", async ({
  page,
}) => {
  await engine((link) => link.setRule("move", "ask"));
  const agent = await Agent.connect();
  await openBench(page);
  await arrange(page, BENCH_PLOTS);
  await stir();

  await agent.call("machine");
  await agent.call("signals", { matching: "motor-1" });
  await agent.call("read", {
    signals: ["motor-1/position", "motor-1/power"],
    seconds: 30,
  });
  const turn = {
    component: "motor-1",
    command: { do: "motor_go_for", rpm: 600, revolutions: 1 },
  };
  const refused = agent.call("control", {
    component: "motor-1",
    command: { do: "motor_power", power: 1 },
  });
  const first = page.getByTestId("agent-request").first();
  await expect(first).toBeVisible();
  await first.getByRole("button", { name: "Refuse" }).click();
  await refused;

  const moving = agent.call("control", turn);
  const request = page.getByTestId("agent-request");
  await expect(request).toContainText("Turn motor-1 1 revolution at 600 rpm");
  await expect(request).toHaveCSS("opacity", "1");
  await page.mouse.move(0, 0);
  await shot(page, "agent-request");
  await request.getByRole("button", { name: "Allow" }).click();
  await moving;
  await agent.call("read", { signals: ["motor-1/position"], seconds: 5 });

  await page.getByRole("button", { name: "Agents", exact: true }).click();
  const calls = page.getByRole("list", { name: "Agent calls" });
  await expect(calls.getByRole("listitem").first()).toBeVisible();
  await calls
    .locator('li[data-state="refused"]')
    .last()
    .getByRole("button")
    .click();
  await page.mouse.move(0, 0);
  await shot(page, "agent-calls");

  await page.getByTestId("agents").click();
  await expect(page.getByTestId("agents-connected")).toHaveText(
    "1 agent connected",
  );
  await shot(
    page,
    "agent-rules",
    page
      .locator("section")
      .filter({ hasText: "What agents may do without asking" }),
  );
  agent.close();
});

test("recordings, an episode, and playing one back", async ({ page }) => {
  await openBench(page);
  await arrange(page, BENCH_PLOTS);
  await page.getByTestId("recordings").click();
  await page.getByLabel("Name of the recording").fill("grasp test");
  await page.getByRole("button", { name: "Record", exact: true }).click();

  // Something to see in the recording: the motor one way, then the other.
  await engine(async (link) => {
    await link.control("motor-1", { do: "motor_power", power: 0.5 });
  });
  await page.waitForTimeout(3000);
  await engine(async (link) => {
    await link.control("motor-1", { do: "motor_power", power: -0.3 });
  });
  await page.waitForTimeout(3000);
  await engine((link) => link.stop());
  await page.waitForTimeout(1500);

  await place(page, "Timeline").click();
  await measure(page, 0.35, 0.8);
  await measurement(page).getByRole("button", { name: "Mark episode" }).click();
  const name = measurement(page).getByLabel("Name of the episode");
  await name.fill("grasp attempt");
  await name.press("Enter");
  await page.mouse.move(0, 0);
  await shot(page, "episode");
  await page.keyboard.press("Escape");

  await page.getByTestId("recordings").click();
  await page.getByRole("button", { name: "End recording" }).click();
  await expect(
    page.getByRole("button", { name: "Play back grasp test" }),
  ).toBeVisible({ timeout: 15_000 });
  await shot(page, "recordings", { height: 400 });

  await page.getByRole("button", { name: "Play back grasp test" }).click();
  await expect(page.getByTestId("playback")).toContainText("Playing back");
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
  await page.mouse.move(0, 0);
  await shot(page, "playback");
  await page.getByRole("button", { name: "Back to live" }).click();
});

test("a camera beside the plots, finding in the recordings, and an alert", async ({
  page,
}) => {
  await openBench(page);
  await arrange(page, BENCH_PLOTS);

  // Pictures are kept only while a camera is shown, so it is shown before the
  // machine moves, and the pointer then picks a moment of what was kept.
  await page.getByRole("button", { name: "Camera", exact: true }).click();
  const picture = page.getByTestId("camera-panel-picture");
  await expect(picture).toHaveAttribute("data-t-ns", /\d+/, {
    timeout: 15_000,
  });
  await stir();
  const box = await plots(page).first().getByTestId("plot-body").boundingBox();
  if (!box) throw new Error("no plot to point at");
  await page.mouse.move(box.x + box.width * 0.6, box.y + box.height / 2);
  await expect(picture).toHaveAttribute("data-moment", /^at\|/);
  await shot(page, "timeline-camera");
  await page.getByRole("button", { name: "Camera", exact: true }).click();

  // The recordings made so far hold the motor at half power for a while.
  await page.getByTestId("recordings").click();
  const section = page.getByTestId("find-recordings");
  await section.getByLabel("Signal to look in").selectOption("motor-1/power");
  await section.getByLabel("Side of the value").selectOption("above");
  await section.getByLabel("Value", { exact: true }).fill("0.4");
  await section.getByRole("button", { name: "Find", exact: true }).click();
  await expect(page.getByTestId("find-summary")).toContainText("searched.");
  await expect(page.getByTestId("found-recording").first()).toBeVisible();
  await page.mouse.move(0, 0);
  await shot(page, "find", { height: 560 });

  // Watched from now on: the motor goes past the value and stays there.
  await section.getByRole("button", { name: "Watch", exact: true }).click();
  const alert = section.getByTestId("alert");
  await expect(alert).toBeVisible();
  await engine((link) =>
    link.control("motor-1", { do: "motor_power", power: 0.6 }),
  );
  await expect(alert).toHaveAttribute("data-tripped", "true", {
    timeout: 10_000,
  });
  await page.mouse.move(0, 0);
  await shot(page, "alert", { height: 560 });

  // Back under the value for over a second ends the stretch, which marks an
  // episode; the alert is deleted so nothing after this is watched.
  await engine((link) => link.stop());
  await expect(alert).toHaveAttribute("data-tripped", "false", {
    timeout: 10_000,
  });
  await page.waitForTimeout(1500);
  await alert.getByRole("button", { name: /^Stop watching / }).click();
  await expect(alert).toHaveCount(0);
});

test("tuning a simulated motor, three steps compared", async ({ page }) => {
  if (!existsSync(MODULE)) {
    execFileSync("go", ["build", "-o", MODULE, "."], {
      cwd: path.join(REPO, "modules/robot"),
      stdio: "inherit",
    });
  }
  mkdirSync(ROBOTS_FOLDER, { recursive: true });
  const file = path.join(ROBOTS_FOLDER, "sim-motor.json");
  const pins = { dir: "11", pwm: "13" };
  writeFileSync(
    file,
    JSON.stringify(
      {
        network: { bind_address: "localhost:18191" },
        modules: [{ type: "local", name: "disrupt", executable_path: MODULE }],
        components: [
          {
            name: "board1",
            api: "rdk:component:board",
            model: "rdk:builtin:fake",
          },
          {
            name: "enc1",
            api: "rdk:component:encoder",
            model: "disrupt:sim:encoder",
            attributes: {
              board: "board1",
              pins,
              ticks_per_rotation: 1000,
              max_rpm: 120,
              time_constant_ms: 80,
              delay_ms: 5,
              deadband: 0.05,
            },
          },
          {
            name: "motor1",
            api: "rdk:component:motor",
            model: "rdk:builtin:gpio",
            attributes: {
              board: "board1",
              pins,
              encoder: "enc1",
              ticks_per_rotation: 1000,
              max_rpm: 120,
              control_parameters: { p: 0.09, i: 0.6, d: 0 },
            },
          },
        ],
      },
      null,
      2,
    ),
  );

  await page.goto(PAGE);
  await page.getByLabel("Machine address").fill(file);
  await page.getByRole("button", { name: "Run", exact: true }).click();
  await expect(machineButton(page)).toHaveAttribute("data-state", "connected", {
    timeout: 40_000,
  });
  await expect(place(page, "Tuning")).toBeVisible({ timeout: 30_000 });
  await place(page, "Tuning").click();
  const tuning = page.getByTestId("tuning");
  const runs = page.getByTestId("step-run");
  const gain = (term: string) =>
    tuning.getByRole("textbox", { name: `${term} gain` });

  await tuning.getByRole("button", { name: "Step", exact: true }).click();
  await expect(runs).toHaveCount(1, { timeout: 20_000 });
  await gain("P").fill("0.3");
  await tuning.getByRole("button", { name: "Apply and step" }).click();
  await expect(runs).toHaveCount(2, { timeout: 25_000 });
  await gain("P").fill("0.15");
  await gain("I").fill("1.5");
  await tuning.getByRole("button", { name: "Apply and step" }).click();
  await expect(runs).toHaveCount(3, { timeout: 25_000 });
  await page.mouse.move(0, 0);
  await shot(page, "tuning");

  await engine((link) => link.disconnectMachine());
});
