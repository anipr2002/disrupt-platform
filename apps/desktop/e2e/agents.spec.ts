import { once } from "node:events";
import { mkdtempSync, writeFileSync } from "node:fs";
import { createConnection, type Socket } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { DataLink } from "../src/lib/datalink/client";
import { AGENT_SOCKET } from "./agent-socket";
import { frameCount } from "./helpers";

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

test("show how to connect an agent, and that one is", async ({ page }) => {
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
  const lines = page.locator("code");
  await expect(lines.first()).toHaveText(
    new RegExp(`^claude mcp add disrupt -- \\S+ mcp --socket ${AGENT_SOCKET}$`),
  );
  await expect(lines.nth(1)).toHaveText(/^codex mcp add disrupt -- /);
  await page.screenshot({ path: "test-results/agents-page.png" });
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
