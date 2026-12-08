import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DataLink } from "./client";

/** Stands in for the browser's WebSocket, and lets a test play the server. */
class FakeSocket {
  static readonly OPEN = 1;
  static last: FakeSocket;

  readyState = 0;
  binaryType = "";
  sent: Record<string, unknown>[] = [];
  onopen: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onclose: (() => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;

  constructor(readonly url: string) {
    FakeSocket.last = this;
  }

  send(text: string): void {
    this.sent.push(JSON.parse(text));
  }

  close(): void {
    this.readyState = 3;
    this.onclose?.();
  }

  open(): void {
    this.readyState = FakeSocket.OPEN;
    this.onopen?.();
  }

  reply(data: unknown): void {
    this.onmessage?.({ data });
  }
}

async function connected() {
  const connecting = DataLink.connect({ url: "ws://engine", token: "secret" });
  const socket = FakeSocket.last;
  socket.open();
  return { link: await connecting, socket };
}

beforeEach(() => {
  vi.stubGlobal("WebSocket", FakeSocket);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("DataLink's platform account", () => {
  it("should ask the engine to sign in and hear the code to type", async () => {
    const { link, socket } = await connected();

    const asked = link.platformSignIn("http://127.0.0.1:4890");
    expect(socket.sent.at(-1)).toEqual({
      type: "platform_sign_in",
      id: 1,
      server: "http://127.0.0.1:4890",
    });
    socket.reply(
      JSON.stringify({
        type: "platform_account",
        id: 1,
        server: "http://127.0.0.1:4890",
        standing: {
          state: "waiting",
          code: "ABCD2345",
          page: "http://127.0.0.1:4894/device?user_code=ABCD2345",
          expires_in: 600,
        },
      }),
    );

    await expect(asked).resolves.toEqual({
      state: "waiting",
      code: "ABCD2345",
      page: "http://127.0.0.1:4894/device?user_code=ABCD2345",
      expiresIn: 600,
    });
  });

  it("should send each account request by its own type", async () => {
    const { link, socket } = await connected();

    void link.platformAccount("http://a");
    void link.platformSignOut("http://a");
    void link.platformOpenPage("http://a");

    expect(socket.sent.map((sent) => sent.type)).toEqual([
      "platform_account",
      "platform_sign_out",
      "platform_open_page",
    ]);
  });

  it("should give the engine's refusal to whoever asked", async () => {
    const { link, socket } = await connected();

    const asked = link.platformSignOut("http://a");
    socket.reply(
      JSON.stringify({ type: "error", id: 1, message: "nothing answers" }),
    );

    await expect(asked).rejects.toThrow("nothing answers");
  });
});
