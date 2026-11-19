import { once } from "node:events";
import { createConnection, type Socket } from "node:net";

/** What a tool gives back, as MCP carries it. */
export interface ToolResult {
  isError?: boolean;
  content: { type: string; text?: string }[];
  structuredContent?: Record<string, unknown>;
}

/** The text a tool gave back. */
export const said = (result: ToolResult) =>
  result.content.map((block) => block.text ?? "").join("");

/** An agent speaking MCP to an engine's socket, as `disrupt mcp` passes it on. */
export class McpAgent {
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

  /** An agent connected to the engine's socket at `path`, calling itself "Test agent". */
  static async connect(path: string): Promise<McpAgent> {
    const socket = createConnection(path);
    await once(socket, "connect");
    const agent = new McpAgent(socket);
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
