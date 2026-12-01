import { describe, expect, it } from "vitest";
import type { BridgeStatus } from "./bridge";
import {
  addressOf,
  agoText,
  connectionOf,
  plainCause,
  secondsToRetry,
  serverName,
  type Trying,
  tryingText,
} from "./connection";

const S = 1_000_000_000n;

const status = (change: Partial<BridgeStatus>): BridgeStatus => ({
  kind: "foxglove",
  name: "ws://robot.local:8765",
  paths: [],
  epoch: 0,
  playback: null,
  compared: [],
  state: "connecting",
  url: "ws://robot.local:8765",
  problem: null,
  server: null,
  sinceNs: null,
  topics: 0,
  problems: 0,
  ...change,
});

const trying = (change: Partial<Trying> = {}): Trying => ({
  attempts: 0,
  retryNs: null,
  cause: null,
  raw: null,
  ...change,
});

describe("addressOf", () => {
  it("should give the address without its scheme or a trailing slash", () => {
    expect(addressOf("ws://127.0.0.1:8765/")).toBe("127.0.0.1:8765");
    expect(addressOf("wss://robot.example:443")).toBe("robot.example:443");
  });

  it("should give nothing for no address", () => {
    expect(addressOf(null)).toBe("");
  });
});

describe("connectionOf", () => {
  it("should show a connected source as it is", () => {
    expect(connectionOf(status({ state: "connected" }))).toEqual({
      at: "connected",
    });
  });

  it("should always show files as they are, whatever their state", () => {
    expect(
      connectionOf(status({ kind: "files", state: "connecting", url: null })),
    ).toEqual({ at: "connected" });
  });

  it("should show nothing in the way while no source is open", () => {
    expect(connectionOf(status({ state: "idle" }))).toEqual({
      at: "connected",
    });
  });

  it("should say it is reaching a source on the first attempt, before anything fails", () => {
    expect(connectionOf(status({}))).toEqual({
      at: "reaching",
      address: "robot.local:8765",
    });
  });

  it("should give way to why a source never answered", () => {
    expect(
      connectionOf(
        status({
          attempts: 2,
          retryNs: 9n * S,
          problem: "could not connect: Connection refused (os error 61)",
        }),
      ),
    ).toEqual({
      at: "unreached",
      address: "robot.local:8765",
      attempts: 2,
      retryNs: 9n * S,
      cause:
        "Nothing is listening on port 8765. Is foxglove_bridge running, and on that port?",
      raw: "could not connect: Connection refused (os error 61)",
    });
  });

  it("should count a first attempt that failed as never reached, though no attempt is counted yet", () => {
    expect(connectionOf(status({ problem: "timed out" })).at).toBe("unreached");
  });

  it("should say when a source that answered once was lost", () => {
    expect(
      connectionOf(
        status({ state: "reconnecting", sinceNs: 5n * S, attempts: 1 }),
      ),
    ).toEqual({
      at: "lost",
      address: "robot.local:8765",
      sinceNs: 5n * S,
      attempts: 1,
      retryNs: null,
      cause: null,
      raw: null,
    });
  });

  it("should name the source by what it is called when it has no address", () => {
    expect(connectionOf(status({ url: null, name: "ws://named:1" }))).toEqual({
      at: "reaching",
      address: "named:1",
    });
  });
});

describe("serverName", () => {
  it("should name rosbridge for a rosbridge, and foxglove_bridge otherwise", () => {
    expect(serverName("rosbridge")).toBe("rosbridge");
    expect(serverName("foxglove")).toBe("foxglove_bridge");
    expect(serverName(null)).toBe("foxglove_bridge");
  });
});

describe("plainCause", () => {
  it("should say nothing listens on the port when refused", () => {
    expect(
      plainCause(
        "Connection refused (os error 61)",
        "10.0.0.2:9090",
        "rosbridge",
      ),
    ).toBe(
      "Nothing is listening on port 9090. Is rosbridge running, and on that port?",
    );
  });

  it("should say the connection was refused when no port is known", () => {
    expect(plainCause("connection refused", "robot", "foxglove")).toBe(
      "The connection was refused. Is foxglove_bridge running?",
    );
  });

  it("should say no computer has the name, for each way a lookup fails", () => {
    for (const raw of [
      "failed to lookup address information",
      "nodename nor servname provided, or not known",
      "Name or service not known",
      "no such host",
      "Temporary failure in name resolution",
    ])
      expect(plainCause(raw, "rover.local:8765", "foxglove")).toBe(
        "No computer is called rover.local on this network. Check the address.",
      );
  });

  it("should name an IPv6 host without its brackets", () => {
    expect(plainCause("no such host", "[fe80::1]:8765", "foxglove")).toBe(
      "No computer is called fe80::1 on this network. Check the address.",
    );
  });

  it("should ask whether the robot is on the network when nothing answers", () => {
    const words =
      "No answer. Is the address right, and is the robot on this network?";
    expect(plainCause("no answer within 5 s", "a:1", "foxglove")).toBe(words);
    expect(plainCause("operation timed out", "a:1", "foxglove")).toBe(words);
  });

  it("should say there is no route when the network is unreachable", () => {
    const words =
      "This computer has no route to that address. Check the network.";
    expect(plainCause("Network is unreachable", "a:1", "foxglove")).toBe(words);
    expect(plainCause("No route to host", "a:1", "foxglove")).toBe(words);
  });

  it("should say the server closed the connection when it was reset or ended", () => {
    expect(plainCause("Connection reset by peer", "a:1", "rosbridge")).toBe(
      "rosbridge closed the connection.",
    );
    expect(plainCause("the connection ended", "a:1", "foxglove")).toBe(
      "foxglove_bridge closed the connection.",
    );
  });

  it("should ask whether it is the right port when something else answered", () => {
    for (const raw of [
      "HTTP error: 404",
      "WebSocket handshake failed",
      "no subprotocol in common",
    ])
      expect(plainCause(raw, "a:80", "foxglove")).toBe(
        "Something answered, but not as foxglove_bridge does. Is this the right port?",
      );
  });

  it("should give a cause it does not know as said, without the engine's preamble", () => {
    expect(
      plainCause("Could not connect: TLS is not offered", "a:1", null),
    ).toBe("TLS is not offered");
  });
});

describe("secondsToRetry", () => {
  it("should round the time to the next attempt up", () => {
    expect(secondsToRetry(10n * S, 7_600_000_000n)).toBe(3);
  });

  it("should say no time is left once the attempt is due", () => {
    expect(secondsToRetry(5n * S, 6n * S)).toBe(0);
  });

  it("should say nothing while an attempt is being made", () => {
    expect(secondsToRetry(null, 0n)).toBeNull();
  });
});

describe("tryingText", () => {
  it("should say when it tries again, and which attempt that will be", () => {
    expect(tryingText(trying({ attempts: 3, retryNs: 10n * S }), 7n * S)).toBe(
      "Trying again in 3 s · attempt 4",
    );
  });

  it("should say it is trying now while an attempt is being made or due", () => {
    expect(tryingText(trying({ attempts: 1 }), 0n)).toBe(
      "Trying now · attempt 2",
    );
    expect(tryingText(trying({ attempts: 1, retryNs: S }), 2n * S)).toBe(
      "Trying now · attempt 2",
    );
  });

  it("should count no attempt before any has failed", () => {
    expect(tryingText(trying({ retryNs: 4n * S }), 2n * S)).toBe(
      "Trying again in 2 s",
    );
  });
});

describe("agoText", () => {
  it("should give seconds to a tenth under a minute", () => {
    expect(agoText(0n, 6_249_000_000n)).toBe("6.2 s ago");
  });

  it("should give minutes and whole seconds under an hour", () => {
    expect(agoText(0n, 125n * S + 900_000_000n)).toBe("2 min 5 s ago");
  });

  it("should give minutes from a minute on", () => {
    expect(agoText(0n, 60n * S)).toBe("1 min 0 s ago");
  });

  it("should give hours and minutes after an hour", () => {
    expect(agoText(0n, 2n * 3600n * S + 7n * 60n * S + 30n * S)).toBe(
      "2 h 7 min ago",
    );
  });

  it("should say no time has passed for a moment ahead of the clock", () => {
    expect(agoText(5n * S, 4n * S)).toBe("0.0 s ago");
  });
});
