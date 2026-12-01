/**
 * What a panel is given: its settings and a way to change them, the source it shows and
 * that source's topics, the moment the dashboard shows, and a way to ask for its own
 * data. A panel needs nothing else, and reaches for nothing else: not the data link,
 * not the dashboard, not another panel.
 *
 * Only what changes when a person does something comes as React props (the settings,
 * the topics). What moves on its own, the moment shown, comes as something to read when
 * drawing and to subscribe to, so a panel that draws every frame never renders React
 * every frame (`AGENTS.md`, live data stays out of React state).
 */

/** The kinds of source a dashboard shows. */
export type SourceKind =
  /** A Foxglove WebSocket server: foxglove_bridge on ROS 1 or 2, or the Foxglove SDK. */
  | "bridge"
  /** rosbridge, on ROS 1 or 2. */
  | "rosbridge"
  /** A recording opened from a file: MCAP, a ROS bag, ULog. */
  | "file"
  /** A Viam machine running viam-server. */
  | "machine";

/** The source a dashboard shows. */
export interface Source {
  kind: SourceKind;
  /** As the person knows it, such as `127.0.0.1:18765`. */
  name: string;
  /**
   * The recordings compared with the files open, each in its slot, its topics behind its
   * prefix (`//B/imu`); none otherwise. A panel that compares, as Plot does, draws a
   * path from each.
   */
  compared?: readonly ComparedRecording[];
}

/** One topic of the source, as Foxglove's panels are told of it. */
export interface Topic {
  /** As the source names it, such as `/odom`. */
  name: string;
  /** Its schema's name, such as `nav_msgs/msg/Odometry`. */
  schemaName: string;
  /** How its messages are written: `cdr`, `ros1`, `protobuf`, `json`, `flatbuffer`. */
  encoding: string;
  /** How its schema is written: `ros2msg`, `ros2idl`, `ros1msg`, `protobuf`, … */
  schemaEncoding: string;
}

/**
 * The moment the dashboard shows, which every panel follows. Read `now()` when drawing:
 * while live it moves every frame, so it is not handed over as a value.
 */
export interface PanelMoment {
  /** The moment shown, nanoseconds since 1970; null before the source has shown any. */
  now(): bigint | null;
  /** True while the dashboard follows the source live, false while it stands still. */
  live(): boolean;
  /** A recording's first and last moments; null for a live source or none at all. */
  range(): { startNs: bigint; endNs: bigint } | null;
  /**
   * Calls `listener` when playback starts or stops following live, or the moment is
   * moved by hand. Not called as a live moment moves on. Gives back how to stop.
   */
  subscribe(listener: () => void): () => void;
}

/**
 * A panel's own data, from the source through Rust: the topics it wants, and questions
 * to its processor. The data link implements it (`src/lib/live/panel-data.ts`, where the
 * type is declared); a panel only says what it needs.
 */
export type { PanelData } from "@/lib/live/panel-data";

import type { ComparedRecording } from "@/lib/live/compare";
import type { PanelData } from "@/lib/live/panel-data";

/** A panel's data where there is none to be had: it wants nothing and is told so. */
export const NO_DATA: PanelData = {
  want: () => {},
  ask: () =>
    Promise.reject(new Error("this source answers no panel's questions")),
};

/** A moment that never moves, for a source with no time, such as none at all. */
export const STILL: PanelMoment = {
  now: () => null,
  live: () => false,
  range: () => null,
  subscribe: () => () => {},
};

/**
 * How a panel acts on the source: publishing, services, parameters and Stop. Only a live
 * connection can act; where the source cannot (files), a panel is given none. Each
 * refusal rejects with the server's own reason. The data link implements it
 * (`src/lib/live/panel-act.ts`).
 */
export interface PanelAct {
  /**
   * Publishes one message, written as JSON with its type's field names, advertising the
   * topic first if this app does not yet. `schema` may be left out for a topic the
   * source offers or this app advertised already.
   */
  publish(
    topic: string,
    schema: string | undefined,
    message: unknown,
  ): Promise<void>;
  /** Says this app will publish on `topic`, as `schema`. */
  advertise(topic: string, schema: string): Promise<void>;
  /** Stops publishing on `topic`. */
  unadvertise(topic: string): Promise<void>;
  /** The services the source answers, with their types. */
  services(): Promise<{ name: string; type: string }[]>;
  /** Calls `service` with a request written as JSON; gives its answer as JSON. */
  call(service: string, request: unknown): Promise<unknown>;
  /** The parameters named, or every one for none. */
  parameters(
    names?: readonly string[],
  ): Promise<{ name: string; value: unknown }[]>;
  /** Sets parameters; gives them as the source then has them. */
  setParameters(
    parameters: readonly { name: string; value: unknown }[],
  ): Promise<{ name: string; value: unknown }[]>;
  /**
   * Stops everything this app publishes, at once: a zero velocity on each topic it
   * advertised as one, then every topic let go of. Says what it did, what failed, and
   * that it cannot stop anything else.
   */
  stop(): Promise<{
    zeroed: string[];
    unadvertised: string[];
    failed: { topic: string; why: string }[];
    cannot: string;
  }>;
  /**
   * Calls `listener` at once on every Stop of the source, the page's or a panel's,
   * before the source answers. Gives back how to stop listening.
   */
  onStop(listener: () => void): () => void;
}

/**
 * The dashboard's variables (`src/lib/dashboard/variables.ts`): named JSON values that
 * message paths read as `$name`, kept with the dashboard. They change when a person
 * changes them, by hand or with a Variable Slider, which may be many times a second, so
 * they come as something to read and subscribe to rather than as a prop: only a panel
 * whose paths name a variable that changed draws again (`src/panels/variables.ts`).
 */
export interface PanelVariables {
  /** Every variable now, by name. */
  get(): Readonly<Record<string, unknown>>;
  /** Sets those named, keeping the rest; `undefined` takes one away. */
  set(patch: Readonly<Record<string, unknown>>): void;
  /** Calls `listener` on each change; gives back how to stop. */
  subscribe(listener: () => void): () => void;
}

/** Variables where a dashboard has none to give: none set, and none can be. */
export const NO_VARIABLES: PanelVariables = {
  get: () => ({}),
  set: () => {},
  subscribe: () => () => {},
};

/**
 * The dashboard's user scripts (`src/lib/user-scripts/`): TypeScript kept with the
 * dashboard under Foxglove's `userNodes`, each turning input topics into an output
 * topic every panel can show. Only the User Scripts panel changes them. Given where the
 * source has topics.
 */
export type { ScriptsStore as PanelScripts } from "@/lib/user-scripts/scripts-store";

import type { ScriptsStore as PanelScripts } from "@/lib/user-scripts/scripts-store";

/** Everything a panel is given. */
export interface PanelContext<Config extends object = Record<string, unknown>> {
  /** The panel's id in the dashboard. */
  id: string;
  /**
   * Its settings: what the dashboard keeps, over the registry's defaults for its type,
   * so a key a layout left out reads as its default.
   */
  config: Config;
  /**
   * Changes its settings. They are kept with the dashboard at once, undone with the
   * arrangement, and exported in Foxglove's layout under the same names.
   */
  setConfig(next: Config | ((config: Config) => Config)): void;
  source: Source;
  /** The source's topics with their schemas, sorted by name. */
  topics: readonly Topic[];
  moment: PanelMoment;
  data: PanelData;
  /** How it acts on the source; absent where the source cannot act, such as files. */
  act?: PanelAct;
  /** The dashboard's variables, which its message paths read as `$name`. */
  variables: PanelVariables;
  /** The dashboard's user scripts; absent where the source has no topics. */
  scripts?: PanelScripts;
}

/** What a panel's component is given. */
export interface PanelProps<Config extends object = Record<string, unknown>> {
  context: PanelContext<Config>;
}
