/**
 * A machine's other parts: the viam-servers its configuration lists as `remotes`,
 * whose components the main part offers as its own. Kept free of React so the rules
 * can be tested.
 *
 * viam-server never says which part a component is on (see `docs/learnings.md`,
 * 2026-11-18), so that is worked out from the configuration: what its own
 * `components` hold is this part's, and the rest came from a remote, whose prefix,
 * when it has one, starts the name. Two parts with a component of the same kind and
 * name hide one of them; only viam-server's health list shows both.
 */

import type { MachineHealth, PartState } from "@/lib/datalink/client";
import { configProblem } from "./config";

/** Another viam-server this machine reaches, as its configuration lists it. */
export interface RemotePart {
  name: string;
  /** `host:port`. */
  address: string;
  /** What starts the name of everything it offers; empty for nothing. */
  prefix: string;
}

/** What a change came to: the new text, or why it cannot be made. */
export type Changed = { text: string } | { problem: string };

/** Which part a component is on. */
export type PartOf =
  | { on: "here" }
  | { on: "remote"; remote: string }
  | { on: "unknown" };

type Config = Record<string, unknown>;

function read(text: string): { config: Config } | { problem: string } {
  const problem = configProblem(text);
  if (problem) return { problem: `Fix the file first: ${problem}` };
  return { config: JSON.parse(text) as Config };
}

/** `config` written back the way `text` was: the same indentation and last line break. */
function write(config: Config, text: string): string {
  const indent = /\n([ \t]+)"/.exec(text)?.[1] ?? "  ";
  const written = JSON.stringify(config, null, indent);
  return text.endsWith("\n") ? `${written}\n` : written;
}

const remotesIn = (config: Config): unknown[] =>
  Array.isArray(config.remotes) ? config.remotes : [];

const asRemote = (entry: unknown): RemotePart | null => {
  if (typeof entry !== "object" || entry === null) return null;
  const { name, address, prefix } = entry as Record<string, unknown>;
  if (typeof name !== "string" || typeof address !== "string") return null;
  return { name, address, prefix: typeof prefix === "string" ? prefix : "" };
};

/** The remotes in `text`, in the order written; null when it is not a configuration. */
export function remotePartsOf(text: string): RemotePart[] | null {
  const got = read(text);
  if ("problem" in got) return null;
  return remotesIn(got.config).flatMap((entry) => {
    const remote = asRemote(entry);
    return remote ? [remote] : [];
  });
}

const ADDRESS = /^[A-Za-z0-9.-]+:(\d{1,5})$/;

/** What is wrong with a new remote, or null when it will do. */
function remoteProblem(
  remote: RemotePart,
  taken: readonly string[],
): string | null {
  if (remote.name === "") return "A part needs a name";
  if (!/^[A-Za-z0-9][A-Za-z0-9_-]*$/.test(remote.name)) {
    return "A name holds only letters, digits, - and _, and starts with a letter or a digit";
  }
  if (taken.includes(remote.name)) {
    return `Another part is called ${remote.name} already`;
  }
  const port = ADDRESS.exec(remote.address)?.[1];
  if (port === undefined || Number(port) < 1 || Number(port) > 65535) {
    return "An address is a host and a port, such as 10.0.0.5:8080";
  }
  if (!/^[A-Za-z0-9_-]*$/.test(remote.prefix)) {
    return "A prefix holds only letters, digits, - and _";
  }
  return null;
}

/** `text` with another remote after the others. */
export function addRemotePart(text: string, wanted: RemotePart): Changed {
  const got = read(text);
  if ("problem" in got) return got;
  const { config } = got;
  if (config.remotes !== undefined && !Array.isArray(config.remotes)) {
    return { problem: "Fix the file first: remotes is not a list" };
  }
  const remote = {
    name: wanted.name.trim(),
    address: wanted.address.trim(),
    prefix: wanted.prefix.trim(),
  };
  const taken = remotesIn(config).flatMap((entry) => {
    const known = asRemote(entry);
    return known ? [known.name] : [];
  });
  const problem = remoteProblem(remote, taken);
  if (problem) return { problem };
  const entry: Record<string, string> = {
    name: remote.name,
    address: remote.address,
  };
  if (remote.prefix !== "") entry.prefix = remote.prefix;
  return {
    text: write({ ...config, remotes: [...remotesIn(config), entry] }, text),
  };
}

/** `text` without the remote called `name`. */
export function removeRemotePart(text: string, name: string): Changed {
  const got = read(text);
  if ("problem" in got) return got;
  const { config } = got;
  const remotes = remotesIn(config);
  const kept = remotes.filter((entry) => asRemote(entry)?.name !== name);
  if (kept.length === remotes.length)
    return { problem: `No part is called ${name}` };
  return { text: write({ ...config, remotes: kept }, text) };
}

/**
 * Which part the component called `name` is on, given the names this part's own
 * configuration holds and its remotes; both null when the configuration is not known.
 */
export function partOf(
  name: string,
  own: readonly string[] | null,
  remotes: readonly RemotePart[] | null,
): PartOf {
  if (own === null || remotes === null) return { on: "unknown" };
  if (own.includes(name) || remotes.length === 0) return { on: "here" };
  const prefixed = remotes.find(
    (r) => r.prefix !== "" && name.startsWith(r.prefix),
  );
  if (prefixed) return { on: "remote", remote: prefixed.name };
  const bare = remotes.filter((r) => r.prefix === "");
  return bare.length === 1
    ? { on: "remote", remote: bare[0].name }
    : { on: "unknown" };
}

/**
 * The components two parts both have, by kind and name. viam-server offers only one
 * of each such pair, so the other cannot be read or moved until a prefix tells them
 * apart.
 */
export function hiddenComponents(
  health: MachineHealth | null,
): { api: string; name: string }[] {
  const seen = new Set<string>();
  const twice = new Map<string, { api: string; name: string }>();
  for (const { api, name } of health?.parts ?? []) {
    if (!api.includes(":component:")) continue;
    const key = `${api}|${name}`;
    if (seen.has(key)) twice.set(key, { api, name });
    seen.add(key);
  }
  return [...twice.values()];
}

/** How each remote stands, by name, as viam-server reports it. */
export function remoteStates(
  health: MachineHealth | null,
): Map<string, { state: PartState; error: string | null }> {
  return new Map(
    (health?.parts ?? [])
      .filter((p) => p.api.startsWith("rdk:remote"))
      .map((p) => [p.name, { state: p.state, error: p.error }]),
  );
}
