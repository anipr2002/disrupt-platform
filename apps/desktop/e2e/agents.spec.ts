import { once } from "node:events";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createConnection, type Socket } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { AGENT_SOCKET, FAKE_CLAUDE_MODELS } from "./agent-socket";
import { contrastOn, css, frameCount, plots } from "./helpers";

/**
 * An agent using the machine through the tool server, and the operator watching and
 * deciding in the window. The engine these tests have to themselves runs its own fake
 * machine on port 18087, so nothing here moves another test's robot.
 */

const ENGINE = { url: "ws://127.0.0.1:4783", token: "agents" };
const PAGE = "/?port=4783&token=agents";

test.describe.configure({ mode: "serial" });

async function engine<T>(ask: (link: DataLink) => Promise<T>): Promise<T> {
  const link = await DataLink.connect(ENGINE);
  try {
    return await ask(link);
  } finally {
    link.close();
  }
}

interface ToolResult {
  isError?: boolean;
  content: { type: string; text?: string }[];
  structuredContent?: Record<string, unknown>;
}

const said = (result: ToolResult) =>
  result.content.map((block) => block.text ?? "").join("");

/** An agent speaking MCP to the app's socket, as `disrupt mcp` passes it on. */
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
        const line = this.buffer.slice(0, end);
        this.buffer = this.buffer.slice(end + 1);
        const message = JSON.parse(line) as { id?: number };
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
      clientInfo: { name: "e2e-agent", title: "Test agent", version: "1" },
    });
    agent.socket.write(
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

  async call(tool: string, args: object = {}): Promise<ToolResult> {
    const reply = (await this.request("tools/call", {
      name: tool,
      arguments: args,
    })) as { result: ToolResult };
    return reply.result;
  }

  close(): void {
    this.socket.end();
  }
}

/** A fake machine for these tests alone, run by their engine. */
function machineFile(): string {
  const dir = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-agents-"));
  const file = path.join(dir, "machine.json");
  writeFileSync(
    file,
    JSON.stringify({
      network: { bind_address: "localhost:18087" },
      components: [
        {
          name: "encoder1",
          api: "rdk:component:encoder",
          model: "rdk:builtin:fake",
        },
        {
          name: "motor1",
          api: "rdk:component:motor",
          model: "rdk:builtin:fake",
          attributes: {
            encoder: "encoder1",
            ticks_per_rotation: 1,
            max_rpm: 1000,
          },
          depends_on: ["encoder1"],
        },
      ],
    }),
  );
  return file;
}

const turn = {
  component: "motor1",
  command: { do: "motor_go_for", rpm: 600, revolutions: 1 },
};

const requests = (page: Page) => page.getByTestId("agent-request");

test.beforeAll(async () => {
  await engine(async (link) => {
    await link.runMachine(machineFile());
    await expect
      .poll(async () => (await link.machine()).state, { timeout: 30_000 })
      .toBe("connected");
  });
});

test.afterAll(async () => {
  await engine((link) => link.disconnectMachine());
});

let agent: Agent;

test.beforeEach(async ({ page }) => {
  await engine(async (link) => {
    // A Stop pressed in a test before holds agents' moves until they are allowed.
    await link.allowAgents();
    await link.setRule("move", "ask");
  });
  agent = await Agent.connect();
  await page.goto(`${PAGE}#/timeline`);
  await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
});

test.afterEach(() => {
  agent.close();
});

test("show that an agent is connected, and offer the assistant", async ({
  page,
}) => {
  await expect(page.getByTestId("agents")).toHaveAttribute(
    "data-connected",
    "1",
  );

  await page.getByTestId("agents").click();

  await expect(page.getByTestId("agents-connected")).toHaveText(
    "1 agent connected",
  );
  await expect(
    page.getByRole("heading", { name: "Agents", level: 1 }),
  ).toBeVisible();
  // No outside agent is told how to connect: the assistant works in the app.
  await expect(page.getByText("Connect an agent")).toHaveCount(0);
  await expect(page.getByTestId("open-assistant")).toBeVisible();
  await page.screenshot({ path: "test-results/agents-page.png" });
});

test("ask the assistant, which thinks, uses the app's tools on the record and answers in Markdown", async ({
  page,
}) => {
  await page.getByTestId("agents").click();
  await page.getByTestId("open-assistant").click();

  // The engine starts a stand-in (`e2e/fixtures/fake-claude.sh`) only once asked.
  const assistant = page.getByTestId("assistant");
  const input = assistant.getByTestId("assistant-input");
  await expect(input).toBeFocused();
  await input.fill("What is on the machine?");
  await input.press("Enter");

  await expect(assistant.getByTestId("assistant-said")).toHaveText(
    "What is on the machine?",
  );
  // What it thought is one line, opened on request.
  const thought = assistant.getByTestId("assistant-thinking-part");
  await expect(thought).toHaveText("Thought");
  await thought.getByRole("button").click();
  await expect(thought).toContainText("Look at the machine first");

  // Each tool call is a card saying what it did, drawn for what the tool answered.
  const machine = assistant.locator('[data-tool="machine"]');
  await expect(machine).toHaveAttribute("data-state", "done");
  await expect(machine).toContainText("Looked at the machine");
  const read = assistant.locator('[data-tool="read"]');
  await expect(read).toHaveAttribute("data-state", "done");
  await expect(read).toContainText("signals synthetic/0 · points 24");
  // A read is open: each signal's latest value, and its shape over the read.
  await expect(read.getByTestId("assistant-read")).toContainText("synthetic/0");
  await expect(
    read.getByTestId("assistant-read").locator("svg path"),
  ).toHaveAttribute("d", /^M.+Z$/);

  // The answer is Markdown: code, bold and a table, with no marks left showing.
  const answer = assistant.getByTestId("assistant-answer");
  await expect(answer).toHaveAttribute("data-live", "false");
  await expect(answer.locator("p").first()).toHaveText(
    "I looked at the machine through machine: two parts.",
  );
  await expect(answer.locator("strong")).toHaveText("two parts");
  await expect(answer.locator("table tbody tr")).toHaveCount(2);
  await expect(answer.locator("table tbody tr").first()).toHaveText(
    "encoder1encoder",
  );
  await expect(answer).not.toContainText("**");
  await expect(assistant.getByTestId("assistant-copy")).toBeVisible();
  await expect(input).toHaveValue("");
  // Its program counts as an agent beside the one the tests connect.
  await expect(page.getByTestId("agents-connected")).toHaveText(
    "2 agents connected",
  );
  // Answers are set at 13 px, a size for a side panel rather than a page.
  await expect(answer.locator("p").first()).toHaveCSS("font-size", "13px");
  // The assistant stands outside the page's inset, on the dark frame, as the sidebar does.
  const sheet = await page.getByTestId("page-inset").boundingBox();
  const column = await assistant.boundingBox();
  expect(sheet && column).toBeTruthy();
  if (sheet && column)
    expect(column.x).toBeGreaterThanOrEqual(sheet.x + sheet.width);
  // The panel is dark beside the dark sidebar, and what it says reads on it: the
  // question, the answer, a tool card's words and the faint line under its title.
  const panel = await css(assistant, "background-color");
  expect(await contrastOn(page, "#fff", [panel])).toBeGreaterThan(15);
  const said = assistant.getByTestId("assistant-said");
  for (const [what, words, under] of [
    ["the question", said, [panel, await css(said, "background-color")]],
    ["the answer", answer.locator("p").first(), [panel]],
    [
      "a tool card",
      machine.getByText("Looked at the machine").first(),
      [panel],
    ],
    ["the model", assistant.getByText(/^Claude Code/).first(), [panel]],
  ] as const) {
    expect(
      await contrastOn(page, await css(words, "color"), [...under]),
      what,
    ).toBeGreaterThanOrEqual(4.5);
  }
  await assistant.screenshot({ path: "test-results/assistant.png" });

  // An answer under way is stopped from the same button, while the bot works and
  // the box says the assistant is at work.
  await input.fill("Wait for it");
  await input.press("Enter");
  const button = assistant.getByTestId("assistant-send");
  await expect(button).toHaveAccessibleName("Stop the answer");
  await expect(assistant.getByTestId("assistant-beam")).toHaveAttribute(
    "data-live",
    "true",
  );
  await expect(assistant.getByTestId("assistant-avatar")).toHaveAttribute(
    "data-state",
    "working",
  );
  await expect(assistant.getByTestId("assistant-title")).toHaveText("Working");
  // Before its first word, an orb and a shimmering word say it is thinking.
  const thinking = assistant.getByTestId("assistant-thinking");
  await expect(thinking).toHaveText("Thinking");
  await expect(thinking.getByTestId("assistant-orb")).toHaveAttribute(
    "data-orb",
    "breathing",
  );
  await expect(thinking.locator(".thinking-shimmer")).toBeVisible();
  await assistant.screenshot({ path: "test-results/assistant-thinking.png" });
  await button.click();
  await expect(assistant.getByText("Stopped.")).toBeVisible();
  await expect(button).toHaveAccessibleName("Send");
  await expect(assistant.getByTestId("assistant-beam")).toHaveAttribute(
    "data-live",
    "false",
  );
  await expect(assistant.getByTestId("assistant-avatar")).toHaveAttribute(
    "data-state",
    "default",
  );

  // Hidden and shown again from the keyboard, the conversation is still there.
  await page.keyboard.press("Meta+I");
  await expect(assistant).toBeHidden();
  await page.keyboard.press("Meta+I");
  await expect(assistant.getByTestId("assistant-said")).toHaveCount(2);
});

test("the assistant looks at the source the app has open through its tools", async ({
  page,
}) => {
  await page.getByTestId("agents").click();
  await page.getByTestId("open-assistant").click();
  const assistant = page.getByTestId("assistant");
  const input = assistant.getByTestId("assistant-input");
  await input.fill("Topics?");
  await input.press("Enter");

  const source = assistant.locator('[data-tool="source"]');
  await expect(source).toHaveAttribute("data-state", "done");
  await expect(source).toContainText("Looked at the source");
  // The stand-in says what the tool told it: this engine has no source open.
  await expect(assistant.getByTestId("assistant-answer")).toHaveText(
    "No source is open.",
  );
});

test("choose the model in the prompt box from those each agent's own program offers", async ({
  page,
}) => {
  rmSync(FAKE_CLAUDE_MODELS, { force: true });
  await page.evaluate(() => localStorage.removeItem("disrupt.assistant.model"));
  const reopen = async () => {
    await page.reload();
    await expect.poll(() => frameCount(page)).toBeGreaterThan(0);
    await page.getByTestId("assistant-toggle").click();
    await expect(page.getByTestId("assistant")).toBeVisible();
  };
  await reopen();
  const assistant = page.getByTestId("assistant");
  const picker = assistant.getByTestId("assistant-model");
  // Named by the model Claude Code says is its default, once asked.
  await expect(picker).toHaveText("Opus 5.5");
  await expect(assistant).toContainText("Claude Code · Opus 5.5");

  const input = assistant.getByTestId("assistant-input");
  await input.fill("What is on the machine?");
  await input.press("Enter");
  await expect(assistant.getByTestId("assistant-copy")).toBeVisible();

  // One menu for both agents, each listing what its program offers; Codex hides one.
  await picker.click();
  const options = page.getByTestId("assistant-model-option");
  await expect(options).toHaveText([
    /Opus 5\.5.*default/,
    /Haiku 5\.5/,
    /GPT-Sol.*default/,
  ]);
  await expect(page.getByRole("menu")).toContainText(
    "starts a new conversation",
  );
  await page.screenshot({ path: "test-results/assistant-models.png" });

  // Another model of the same agent takes over the conversation, which goes on.
  await options.filter({ hasText: "Haiku" }).click();
  await expect(picker).toHaveText("Haiku 5.5");
  await expect
    .poll(() => {
      try {
        return readFileSync(FAKE_CLAUDE_MODELS, "utf8").trim();
      } catch {
        return "";
      }
    })
    .toBe("haiku");
  await expect(assistant.getByTestId("assistant-said")).toHaveCount(1);
  await expect(assistant.getByTestId("assistant-problem")).toHaveCount(0);

  // Another agent starts a new conversation, and is remembered.
  await picker.click();
  await options.filter({ hasText: "GPT-Sol" }).click();
  await expect(picker).toHaveText("GPT-Sol");
  await expect(assistant.getByTestId("assistant-said")).toHaveCount(0);
  await reopen();
  await expect(page.getByTestId("assistant-model")).toHaveText("GPT-Sol");
  await page.evaluate(() => localStorage.removeItem("disrupt.assistant.model"));
});

test("allow a move the assistant asked for, from its own answer", async ({
  page,
}) => {
  await page.keyboard.press("Meta+I");
  const assistant = page.getByTestId("assistant");
  const input = assistant.getByTestId("assistant-input");
  await input.fill("Turn motor1 once");
  await input.press("Enter");

  // The move is put to the operator, here as well as in the bar above the page.
  const control = assistant.locator('[data-tool="control"]');
  await expect(control).toHaveAttribute("data-state", "asking");
  await expect(control).toContainText("Waiting for you");
  await expect(assistant.getByTestId("assistant-title")).toHaveText(
    "Waiting for you",
  );
  const asking = control.getByTestId("assistant-asking");
  await expect(asking).toContainText("motor1");
  await assistant.screenshot({ path: "test-results/assistant-asking.png" });

  await asking.getByRole("button", { name: "Allow" }).click();
  await expect(control).toHaveAttribute("data-state", /done|failed/);
  await expect(control.getByTestId("assistant-asking")).toHaveCount(0);
  await expect(assistant.getByTestId("assistant-answer")).toHaveText(
    "I asked to turn motor1.",
  );
});

/** The assistant's column on every frame for `ms`: its width and its contents' opacity. */
async function columnWhile(page: Page, act: () => Promise<void>, ms = 600) {
  await page.evaluate((ms) => {
    const column = document.querySelector<HTMLElement>(
      '[data-panel="assistant"]',
    );
    const samples: { width: number; opacity: number }[] = [];
    const w = window as unknown as { samples: Promise<typeof samples> };
    w.samples = new Promise((resolve) => {
      const start = performance.now();
      const tick = () => {
        const inside = column?.firstElementChild;
        samples.push({
          width: column?.getBoundingClientRect().width ?? 0,
          opacity: inside ? Number(getComputedStyle(inside).opacity) : 0,
        });
        if (performance.now() - start < ms) requestAnimationFrame(tick);
        else resolve(samples);
      };
      tick();
    });
  }, ms);
  await act();
  return page.evaluate(
    () =>
      (
        window as unknown as {
          samples: Promise<{ width: number; opacity: number }[]>;
        }
      ).samples,
  );
}

test("open the assistant as a column with the pointer, and at once from the keyboard", async ({
  page,
}) => {
  // The suite asks for less motion; this test is about the motion itself.
  await page.emulateMedia({ reducedMotion: "no-preference" });
  const toggle = page.getByTestId("assistant-toggle");
  const moving = (samples: { width: number }[]) =>
    samples.filter((s) => s.width > 4 && s.width < 376);

  // Opening, the page makes room over several frames, and the words wait for it.
  const opening = await columnWhile(page, () => toggle.click());
  expect(moving(opening).length).toBeGreaterThan(2);
  expect(opening.at(-1)).toEqual({ width: 380, opacity: 1 });
  expect(
    opening.filter((s) => s.width < 300).every((s) => s.opacity === 0),
  ).toBe(true);
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  await page.screenshot({ path: "test-results/assistant-column.png" });

  // Closing, the words go first: mostly gone while the column is still wide.
  const closing = await columnWhile(page, () => toggle.click());
  expect(moving(closing).length).toBeGreaterThan(2);
  expect(closing.some((s) => s.opacity < 0.5 && s.width > 150)).toBe(true);
  expect(closing.at(-1)?.width).toBe(0);

  // From the keyboard, nothing moves.
  const keyed = await columnWhile(page, () => page.keyboard.press("Meta+I"));
  expect(moving(keyed)).toEqual([]);
  expect(keyed.at(-1)).toEqual({ width: 380, opacity: 1 });
});

test("put a move to the operator, and run it once allowed", async ({
  page,
}) => {
  const moving = agent.call("control", turn);

  const request = requests(page);
  await expect(request).toBeVisible();
  await expect(request).toContainText("Test agent asks to");
  await expect(request.getByRole("heading")).toHaveText(
    "Turn motor1 1 revolution at 600 rpm",
  );
  await expect(request).toContainText(
    'motor1 {"do":"motor_go_for","rpm":600,"revolutions":1}',
  );
  // Once it has finished sliding in.
  await expect(request).toHaveCSS("opacity", "1");
  await page.screenshot({ path: "test-results/agent-request.png" });
  await request.getByRole("button", { name: "Allow" }).click();

  const result = await moving;
  expect(result.isError, said(result)).toBeFalsy();
  expect(result.structuredContent).toEqual({ done: true });
  await expect(requests(page)).toHaveCount(0);
});

test("do nothing the operator refuses, and tell the agent", async ({
  page,
}) => {
  const moving = agent.call("control", turn);

  await requests(page).getByRole("button", { name: "Refuse" }).click();

  const result = await moving;
  expect(result.isError).toBe(true);
  expect(said(result)).toBe("Not done: the operator refused.");
  await expect(requests(page)).toHaveCount(0);
});

test("refuse every move still waiting when the operator presses Stop", async ({
  page,
}) => {
  const first = agent.call("control", turn);
  const second = agent.call("control", {
    component: "motor1",
    command: { do: "motor_power", power: 0.5 },
  });
  await expect(requests(page)).toHaveCount(2);

  await page.getByRole("button", { name: /^Stop\b/ }).click();

  for (const result of await Promise.all([first, second])) {
    expect(said(result)).toBe("Not done: the operator pressed Stop.");
  }
  await expect(requests(page)).toHaveCount(0);
});

test("let moves go ahead without asking once the operator allows them", async ({
  page,
}) => {
  await page.getByTestId("agents").click();
  const moves = page.getByRole("group", { name: "Move its components" });
  await moves.getByText("Allow", { exact: true }).click();
  await expect(moves.getByRole("radio", { name: "Allow" })).toBeChecked();
  await page.keyboard.press("Escape");

  const result = await agent.call("control", turn);

  expect(result.isError, said(result)).toBeFalsy();
  await expect(requests(page)).toHaveCount(0);
});

test("the rule chosen slides under its option after a click, and lands at once after a key", async ({
  page,
}) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.getByTestId("agents").click();
  const moves = page.getByRole("group", { name: "Move its components" });
  const thumb = moves.getByTestId("sliding-thumb");
  const under = (name: string) =>
    moves.evaluate((group, label) => {
      const thumb = group.querySelector<HTMLElement>(
        '[data-testid="sliding-thumb"]',
      );
      const option = [...group.querySelectorAll("label")].find(
        (one) => one.textContent === label,
      );
      if (!thumb || !option) return false;
      const a = thumb.getBoundingClientRect();
      const b = option.getBoundingClientRect();
      return Math.abs(a.left - b.left) < 1 && Math.abs(a.width - b.width) < 1;
    }, name);
  await expect.poll(() => under("Ask")).toBe(true);

  // Every frame's place, read in the page so no frame is missed between round trips.
  const watch = () =>
    thumb.evaluate((element) => {
      const places: number[] = [];
      (window as unknown as { places: number[] }).places = places;
      const started = performance.now();
      const tick = () => {
        places.push(
          Math.round(new DOMMatrix(getComputedStyle(element).transform).m41),
        );
        if (performance.now() - started < 800) requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    });
  const between = async () => {
    await page.waitForTimeout(900);
    const places = await page.evaluate(
      () => (window as unknown as { places: number[] }).places,
    );
    const first = places[0];
    const last = places[places.length - 1];
    return new Set(places.filter((x) => x !== first && x !== last)).size;
  };

  await watch();
  await moves.getByText("Refuse", { exact: true }).click();
  await expect(moves.getByRole("radio", { name: "Refuse" })).toBeChecked();
  expect(await between()).toBeGreaterThan(2);
  expect(await under("Refuse")).toBe(true);

  await moves.getByRole("radio", { name: "Refuse" }).focus();
  await watch();
  await page.keyboard.press("ArrowLeft");
  await expect(moves.getByRole("radio", { name: "Ask" })).toBeChecked();
  expect(await between()).toBe(0);
  expect(await under("Ask")).toBe(true);
  await moves.screenshot({ path: "test-results/agents-rule-thumb.png" });
});

test("refuse a group the operator refuses, without asking", async ({
  page,
}) => {
  await page.getByTestId("agents").click();
  await page
    .getByRole("group", { name: "Move its components" })
    .getByText("Refuse", { exact: true })
    .click();
  await page.keyboard.press("Escape");

  const result = await agent.call("control", turn);

  expect(said(result)).toBe(
    "Not done: the operator does not allow agents to move components.",
  );
  await expect(requests(page)).toHaveCount(0);
});

test("show every call on the timeline, with how it ended", async ({ page }) => {
  await agent.call("signals");
  const moving = agent.call("control", turn);
  await requests(page).getByRole("button", { name: "Refuse" }).click();
  await moving;

  await page.getByRole("button", { name: "Agents", exact: true }).click();

  const calls = page.getByRole("list", { name: "Agent calls" });
  await expect(calls.locator('li[data-tool="signals"]').last()).toContainText(
    "List the signals",
  );
  const refused = calls.locator('li[data-state="refused"]').last();
  await expect(refused).toContainText("Turn motor1 1 revolution at 600 rpm");
  await expect(refused).toContainText("Refused by you");
  await expect(
    page
      .getByTestId("agent-marks")
      .locator('span[data-tone="refused"]')
      .first(),
  ).toBeAttached();

  await refused.getByRole("button").click();
  await expect(refused).toContainText("the operator refused");
  await page.screenshot({ path: "test-results/agent-calls.png" });
});

test("show an episode an agent marked on the timeline, with its note and who marked it", async ({
  page,
}) => {
  const marked = await agent.call("mark_episode", {
    name: "attempt 3",
    note: "overshot by 4%",
    seconds: 2,
  });
  expect(marked.isError ?? false, said(marked)).toBe(false);

  const bar = page
    .getByTestId("episode-marks")
    .getByRole("button", { name: "Go to attempt 3" });
  await expect(bar).toHaveAttribute(
    "title",
    /Marked by Test agent\novershot by 4%$/,
  );
  // Stepped back in time, so the bar stays put under the pointer.
  await page.getByTestId("trace-view").focus();
  await page.keyboard.press("ArrowLeft");
  await bar.click();

  const measurement = page.getByRole("region", { name: "Measurement" });
  await expect(measurement.getByLabel("Name of the episode")).toHaveValue(
    "attempt 3",
  );
  await expect(measurement.getByLabel("Note on the episode")).toHaveValue(
    "overshot by 4%",
  );
  await expect(measurement.getByTestId("episode-by")).toHaveText(
    "Marked by Test agent",
  );
  await page.screenshot({ path: "test-results/agent-episode.png" });

  // The agent finds it again, and so would any other.
  const listed = await agent.call("episodes");
  expect(
    (listed.structuredContent?.episodes as { name: string }[]).map(
      (episode) => episode.name,
    ),
  ).toContain("attempt 3");
});

test("show what an agent did when the recording of it is played back", async ({
  page,
}) => {
  const name = `agent at work ${Date.now()}`;
  await engine((link) => link.record(name));
  const listed = await agent.call("signals");
  expect(listed.isError ?? false, said(listed)).toBe(false);
  // Long enough for the machine's readings to be in the recording too, as they
  // would be in any recording worth playing back.
  await page.waitForTimeout(1500);
  await engine((link) => link.endRecording());

  await page.getByTestId("recordings").click();
  await page.getByRole("button", { name: `Play back ${name}` }).click();

  await expect(page.getByTestId("playback")).toContainText("Playing back");
  await page.getByRole("button", { name: "Agents", exact: true }).click();
  const calls = page.getByRole("list", { name: "Agent calls" });
  await expect(calls.locator('li[data-tool="signals"]').last()).toContainText(
    "List the signals",
  );
  await expect(
    page.getByTestId("agent-marks").locator("span").first(),
  ).toBeAttached();
  await page.screenshot({ path: "test-results/agent-calls-playback.png" });
});

test("show what an agent did in a recording that ended before any sample reached it", async ({
  page,
}) => {
  const name = `agent at once ${Date.now()}`;
  await engine((link) => link.record(name));
  const listed = await agent.call("signals");
  expect(listed.isError ?? false, said(listed)).toBe(false);
  // Ended at once, so the call is the only thing in it.
  await engine((link) => link.endRecording());

  await page.getByTestId("recordings").click();
  await page.getByRole("button", { name: `Play back ${name}` }).click();

  await expect(page.getByTestId("playback")).toContainText("Playing back");
  await page.getByRole("button", { name: "Agents", exact: true }).click();
  const calls = page.getByRole("list", { name: "Agent calls" });
  await expect(calls.locator('li[data-tool="signals"]').last()).toContainText(
    "List the signals",
  );
  await expect(
    page.getByTestId("agent-marks").locator("span").first(),
  ).toBeAttached();
  await page.screenshot({
    path: "test-results/agent-calls-playback-empty.png",
  });
});

test("show how much of their plans Claude Code and Codex have left", async ({
  page,
}) => {
  await page.getByTestId("agents").click();

  // The engine asks stand-ins (`e2e/fixtures/fake-claude.sh` and `fake-codex.sh`).
  const claude = page.getByTestId("usage-claude");
  await expect(claude).toContainText("Claude Code");
  await expect(claude).toContainText("Max");
  const windows = claude.getByTestId("usage-window");
  await expect(windows).toHaveCount(3);
  await expect(windows.nth(0)).toContainText("Session");
  await expect(windows.nth(0)).toContainText("58%");
  await expect(windows.nth(0)).toContainText(/resets in 2h 1[01]m/);
  await expect(windows.nth(1)).toContainText("Weekly");
  await expect(windows.nth(1)).toContainText("42%");
  await expect(windows.nth(1)).toContainText(/resets in 1d 3h/);
  await expect(windows.nth(2)).toContainText("Weekly · Fable");
  await expect(windows.nth(2)).toContainText("100%");

  await expect(page.getByTestId("usage-codex")).toContainText(
    "Codex is not signed in with ChatGPT, so it has no usage limits",
  );
  await page.getByTestId("usage-limits").screenshot({
    path: "test-results/agents-usage-limits.png",
  });
});

test("a stretch Shift-dragged on the plots is asked about, its numbers sent with the question", async ({
  page,
}) => {
  // Marked across the middle of the first plot, as the measurement is.
  const body = plots(page).first().getByTestId("plot-body");
  const box = await body.boundingBox();
  if (!box) throw new Error("the plot is not on screen");
  await page.mouse.move(box.x + box.width * 0.3, box.y + box.height / 2);
  await page.keyboard.down("Shift");
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * 0.7, box.y + box.height / 2, {
    steps: 8,
  });
  await page.mouse.up();
  await page.keyboard.up("Shift");
  const measurement = page.getByRole("region", { name: "Measurement" });
  const duration = await measurement
    .getByTestId("measure-duration")
    .textContent();

  // Handed to the assistant, which opens with it waiting in the box.
  await measurement.getByTestId("measure-ask").click();
  const assistant = page.getByTestId("assistant");
  await expect(assistant).toBeVisible();
  const waiting = assistant.getByRole("list", { name: "Slices to ask about" });
  await expect(waiting.getByTestId("assistant-slice")).toHaveCount(1);
  await expect(waiting.getByTestId("assistant-slice")).toContainText(
    duration ?? "",
  );
  const input = assistant.getByTestId("assistant-input");
  await expect(input).toBeFocused();
  await expect(input).toHaveAttribute("placeholder", /about this slice$/);

  // Sent with the question: the bubble shows the slice as its chip, then the words
  // alone, and the box lets go of it.
  await input.fill("What happened here?");
  await input.press("Enter");
  const asked = assistant.getByRole("list", { name: "Slices asked about" });
  await expect(asked.getByTestId("assistant-slice")).toContainText(
    duration ?? "",
  );
  await expect(assistant.getByTestId("assistant-said").last()).toHaveText(
    "What happened here?",
  );
  await expect(waiting).toHaveCount(0);
  await expect(assistant.getByTestId("assistant-answer").last()).toContainText(
    "two parts",
  );
  await assistant.screenshot({ path: "test-results/assistant-slice.png" });
});
