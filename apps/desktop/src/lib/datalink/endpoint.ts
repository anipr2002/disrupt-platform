/**
 * Finds the engine's data link.
 *
 * Inside the desktop app the Rust side picks a random port and token at startup and
 * hands them over through a Tauri command. In a plain browser (development and
 * end-to-end tests) the UI talks to `disrupt-headless`, which uses fixed values.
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
  return {
    url: process.env.NEXT_PUBLIC_DISRUPT_DATA_URL ?? "ws://127.0.0.1:4780",
    token: process.env.NEXT_PUBLIC_DISRUPT_TOKEN ?? "dev",
  };
}
