/**
 * A ROS bridge started on this computer, as the engine says it stands
 * (`disrupt_live::launch`), and the words the home screen says about it. The engine
 * starts it under the ROS installed here or in Docker, and connects to it once it says
 * it listens; this file only reads what it says.
 */

/** A bridge that can be started here. */
export type LaunchKind = "foxglove" | "rosbridge";

/** Where the bridge started here is. */
export type LaunchState =
  | "idle"
  | "building"
  | "starting"
  | "running"
  | "failed";

/** What starting one kind of bridge here would do. */
export interface LaunchOffer {
  kind: LaunchKind;
  /** How it would run, such as `ROS 2 Jazzy` or `Docker, ROS 2 Jazzy`. */
  way: string | null;
  /** Why it cannot be started here, when it cannot. */
  cannot: string | null;
  /** What to know before starting it, if anything. */
  caveat: string | null;
}

/** The bridge started here, and what starting each kind would do. */
export interface LaunchStatus {
  state: LaunchState;
  kind: LaunchKind | null;
  way: string | null;
  url: string | null;
  problem: string | null;
  /** Its last lines, oldest first. */
  log: string[];
  offers: LaunchOffer[];
}

/** A `source_launch` reply as it travels. */
export interface WireLaunch {
  type: "source_launch";
  id: number;
  state: LaunchState;
  kind: LaunchKind | null;
  way: string | null;
  url: string | null;
  problem: string | null;
  log?: string[];
  offers?: LaunchOffer[];
}

export function readLaunch(wire: WireLaunch): LaunchStatus {
  return {
    state: wire.state,
    kind: wire.kind,
    way: wire.way,
    url: wire.url,
    problem: wire.problem,
    log: wire.log ?? [],
    offers: wire.offers ?? [],
  };
}

/** The package each bridge is, as people know it. */
export const LAUNCH_PACKAGE: Record<LaunchKind, string> = {
  foxglove: "foxglove_bridge",
  rosbridge: "rosbridge_server",
};

/** Whether the bridge started here is on its way up. */
export function launching(status: LaunchStatus | null): boolean {
  return status?.state === "building" || status?.state === "starting";
}

/** What the home screen says about starting `kind` here, beside its button. */
export interface LaunchLine {
  /** What the button says, or null when there is no button. */
  action: string | null;
  /** The words beside it. */
  words: string;
  /** Whether those words are a refusal or a failure, said in red. */
  wrong: boolean;
}

/**
 * The line under the bridge form for `kind`: how starting one would run, how the one
 * started is getting on, or why it cannot be started.
 */
export function launchLine(
  status: LaunchStatus | null,
  kind: LaunchKind,
): LaunchLine {
  const name = LAUNCH_PACKAGE[kind];
  if (!status) return { action: null, words: "", wrong: false };
  const mine = status.kind === kind;
  if (mine && status.state === "building") {
    return {
      action: "Stop",
      words: `Building ${name}'s image for ${status.way ?? "Docker"}, the first time only`,
      wrong: false,
    };
  }
  if (mine && status.state === "starting") {
    return {
      action: "Stop",
      words: `Starting ${name} on ${status.way ?? "this computer"}`,
      wrong: false,
    };
  }
  if (mine && status.state === "running") {
    return {
      action: "Stop",
      words: `${name} runs here on ${status.way ?? "this computer"}, at ${
        status.url ?? ""
      }. It stops when Disrupt does`,
      wrong: false,
    };
  }
  const offer = status.offers.find((o) => o.kind === kind);
  if (mine && status.state === "failed" && status.problem) {
    return { action: "Try again", words: status.problem, wrong: true };
  }
  if (!offer) return { action: null, words: "", wrong: false };
  if (offer.cannot) return { action: null, words: offer.cannot, wrong: false };
  return {
    action: "Start on this computer",
    words: [`With ${offer.way}`, offer.caveat].filter(Boolean).join(". "),
    wrong: false,
  };
}

/** How often the engine is asked how the bridge started here is getting on. */
export const LAUNCH_POLL_MS = 400;
