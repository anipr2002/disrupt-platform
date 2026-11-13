/**
 * Finds the engine's data link.
 *
 * Inside the desktop app the Rust side picks a random port and token at startup and
 * hands them over through a Tauri command. In a plain browser (development and
 * end-to-end tests) the UI talks to `disrupt-headless`, which uses fixed values unless
 * the page's address names another port.
 */

export interface DataEndpoint {
  url: string;
  token: string;
}

const isTauri = () =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export async function resolveEndpoint(): Promise<DataEndpoint> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<DataEndpoint>("data_endpoint");
  }
  const usual = {
    url: process.env.NEXT_PUBLIC_DISRUPT_DATA_URL ?? "ws://127.0.0.1:4780",
    token: process.env.NEXT_PUBLIC_DISRUPT_TOKEN ?? "dev",
  };
  // `?port=4790&token=…` points one page at another engine on this computer, so a
  // benchmark can run its own without rebuilding the UI. Only a port can be given,
  // never a host, so the page can only ever reach this computer.
  const search =
    typeof window === "undefined" ? "" : (window.location?.search ?? "");
  const asked = new URLSearchParams(search);
  const port = Number(asked.get("port") ?? "");
  if (!Number.isInteger(port) || port < 1 || port > 65535) return usual;
  return {
    url: `ws://127.0.0.1:${port}`,
    token: asked.get("token") ?? usual.token,
  };
}
