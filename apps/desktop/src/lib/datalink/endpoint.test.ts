import { afterEach, describe, expect, it, vi } from "vitest";
import { resolveEndpoint } from "./endpoint";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

afterEach(() => {
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
  invoke.mockReset();
});

describe("resolveEndpoint, in a plain browser", () => {
  it("defaults to the headless engine's fixed address and token", async () => {
    await expect(resolveEndpoint()).resolves.toEqual({
      url: "ws://127.0.0.1:4780",
      token: "dev",
    });
  });

  it("uses an address and token from the environment when they are set", async () => {
    vi.stubEnv("NEXT_PUBLIC_DISRUPT_DATA_URL", "ws://127.0.0.1:9000");
    vi.stubEnv("NEXT_PUBLIC_DISRUPT_TOKEN", "other");

    await expect(resolveEndpoint()).resolves.toEqual({
      url: "ws://127.0.0.1:9000",
      token: "other",
    });
  });

  it("uses a port and token from the page's address, on this computer", async () => {
    vi.stubGlobal("window", {
      location: { search: "?port=4790&token=bench" },
    });

    await expect(resolveEndpoint()).resolves.toEqual({
      url: "ws://127.0.0.1:4790",
      token: "bench",
    });
  });

  it("keeps the usual token when the page's address names only a port", async () => {
    vi.stubGlobal("window", { location: { search: "?port=4790" } });

    await expect(resolveEndpoint()).resolves.toEqual({
      url: "ws://127.0.0.1:4790",
      token: "dev",
    });
  });

  it.each([
    "4790.5",
    "70000",
    "0",
    "evil.example:80",
    "",
  ])("ignores a port of %j", async (port) => {
    vi.stubGlobal("window", { location: { search: `?port=${port}` } });

    await expect(resolveEndpoint()).resolves.toEqual({
      url: "ws://127.0.0.1:4780",
      token: "dev",
    });
  });

  it("does not ask Tauri for anything", async () => {
    await resolveEndpoint();

    expect(invoke).not.toHaveBeenCalled();
  });
});

describe("resolveEndpoint, inside the desktop app", () => {
  it("ignores a port in the page's address", async () => {
    vi.stubGlobal("window", {
      __TAURI_INTERNALS__: {},
      location: { search: "?port=4790&token=bench" },
    });
    invoke.mockResolvedValue({ url: "ws://127.0.0.1:51234", token: "random" });

    await expect(resolveEndpoint()).resolves.toEqual({
      url: "ws://127.0.0.1:51234",
      token: "random",
    });
  });

  it("asks the Rust side for the address and token it chose", async () => {
    vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
    invoke.mockResolvedValue({ url: "ws://127.0.0.1:51234", token: "random" });

    const endpoint = await resolveEndpoint();

    expect({ endpoint, asked: invoke.mock.calls }).toEqual({
      endpoint: { url: "ws://127.0.0.1:51234", token: "random" },
      asked: [["data_endpoint"]],
    });
  });
});
