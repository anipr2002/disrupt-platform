/**
 * A ROS bridge started from the app, as the engine says it stands
 * (`disrupt_live::launch`), and the words the home screen says about each way to
 * start one: under a ROS installed here, beside a container running ROS, or in a new
 * container, on this computer's Docker or a remote one reached over `ssh://`. The
 * engine starts it and connects to it once it says it listens; this file only reads
 * what it says.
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

/** One way to start a bridge. */
export interface LaunchWay {
  /** What it is started by (`source_launch_start`'s `way`). */
  id: string;
  /** `ROS 2 Jazzy`, `Beside talker`, `A new container`. */
  title: string;
  /** Where it is, or what it is beside. */
  detail: string;
  /** Why this bridge cannot be started this way, if it cannot. */
  cannot: string | null;
  /** The command that would make it possible, when one is known. */
  install: string | null;
  /** What to know before starting it, if anything. */
  caveat: string | null;
  /** The distributions a container can run, the first preferred. */
  distros: string[];
  /** The distributions whose image is built already. */
  built: string[];
}

/** Ways offered together: this computer's ROS, or one Docker engine's. */
export interface LaunchGroup {
  /** `here`, or `docker:<context>`. */
  id: string;
  /** `This computer`, `Docker, OrbStack`, `pi@robot.local`. */
  title: string;
  /** The Docker context and what it is. */
  detail: string | null;
  /** Why nothing is offered in it, when nothing is. */
  problem: string | null;
  ways: LaunchWay[];
}

/** Every way to start one kind of bridge. */
export interface LaunchOffer {
  kind: LaunchKind;
  /** How a press naming no way would run it, such as `ROS 2 Jazzy`. */
  way: string | null;
  /** Why it cannot be started with no way named. */
  cannot: string | null;
  groups: LaunchGroup[];
}

/** The bridge started here, and every way each kind could be. */
export interface LaunchStatus {
  state: LaunchState;
  kind: LaunchKind | null;
  way: string | null;
  /** The way it was started by. */
  wayId: string | null;
  url: string | null;
  problem: string | null;
  /** Its last lines, oldest first. */
  log: string[];
  offers: LaunchOffer[];
  /** Whether Docker's contexts are being asked now. */
  looking: boolean;
}

/** A `source_launch` reply as it travels. */
export interface WireLaunch {
  type: "source_launch";
  id: number;
  state: LaunchState;
  kind: LaunchKind | null;
  way: string | null;
  way_id?: string | null;
  url: string | null;
  problem: string | null;
  log?: string[];
  looking?: boolean;
  offers?: {
    kind: LaunchKind;
    way: string | null;
    cannot: string | null;
    groups?: LaunchGroup[];
  }[];
}

export function readLaunch(wire: WireLaunch): LaunchStatus {
  return {
    state: wire.state,
    kind: wire.kind,
    way: wire.way,
    wayId: wire.way_id ?? null,
    url: wire.url,
    problem: wire.problem,
    log: wire.log ?? [],
    offers: (wire.offers ?? []).map((offer) => ({
      kind: offer.kind,
      way: offer.way,
      cannot: offer.cannot,
      groups: offer.groups ?? [],
    })),
    looking: wire.looking ?? false,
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

/** Every way `kind` could be started, grouped by where. */
export function launchGroups(
  status: LaunchStatus | null,
  kind: LaunchKind,
): LaunchGroup[] {
  return status?.offers.find((o) => o.kind === kind)?.groups ?? [];
}

const ROS1 = new Set([
  "noetic",
  "melodic",
  "lunar",
  "kinetic",
  "jade",
  "indigo",
]);

/** `ROS 2 Jazzy`, as a person names a distribution. */
export function distroTitle(distro: string): string {
  const name = distro.charAt(0).toUpperCase() + distro.slice(1);
  return `ROS ${ROS1.has(distro) ? 1 : 2} ${name}`;
}

/** What a way's row says beside its button. */
export interface WayLine {
  /** What its button says, or null when it has none. */
  action: "Start" | "Stop" | "Try again" | null;
  /** The words under it, if any. */
  words: string | null;
  /** Whether those words are a failure, said in red. */
  wrong: boolean;
  /** Whether the bridge started here is this way's. */
  mine: boolean;
}

/**
 * The line of `way` for `kind`: how the bridge started this way is getting on, why it
 * cannot be started this way, or a button to start it, saying when its image is built
 * first for `distro`.
 */
export function wayLine(
  status: LaunchStatus | null,
  kind: LaunchKind,
  way: LaunchWay,
  distro: string | null = null,
): WayLine {
  const mine =
    status !== null &&
    status.kind === kind &&
    status.wayId === way.id &&
    status.state !== "idle";
  if (mine && status) {
    const name = LAUNCH_PACKAGE[kind];
    switch (status.state) {
      case "building":
        return {
          action: "Stop",
          words: `Building ${name}'s image, the first time only: a few minutes`,
          wrong: false,
          mine,
        };
      case "starting":
        return {
          action: "Stop",
          words: `Starting ${name}`,
          wrong: false,
          mine,
        };
      case "running":
        return {
          action: "Stop",
          words: `Runs at ${status.url ?? ""}. It stops when Disrupt does.`,
          wrong: false,
          mine,
        };
      case "failed":
        return {
          action: "Try again",
          words: status.problem,
          wrong: true,
          mine,
        };
    }
  }
  if (way.cannot)
    return { action: null, words: way.cannot, wrong: false, mine: false };
  const chosen = distro ?? way.distros[0] ?? null;
  const builds =
    chosen !== null && way.distros.length > 0 && !way.built.includes(chosen);
  return {
    action: "Start",
    words: builds
      ? "Builds its image the first time, which takes a few minutes"
      : way.caveat,
    wrong: false,
    mine: false,
  };
}

/**
 * The one line that stands for every way to start `kind` while they are folded away:
 * what can start it, in a few words (`ROS 2 Jazzy here · 1 ROS container in Docker,
 * OrbStack`), or how the bridge started here is getting on.
 */
export function launchSummary(
  status: LaunchStatus | null,
  kind: LaunchKind,
): string {
  if (!status) return "";
  if (status.kind === kind && status.state !== "idle") {
    const where = status.way ?? "";
    switch (status.state) {
      case "building":
        return `Building its image for ${where}`;
      case "starting":
        return `Starting on ${where}`;
      case "running":
        return `Runs on ${where}, at ${status.url ?? ""}`;
      case "failed":
        return `Stopped on ${where}`;
    }
  }
  const parts: string[] = [];
  for (const group of launchGroups(status, kind)) {
    const can = group.ways.filter((way) => !way.cannot);
    if (can.length === 0) continue;
    if (group.id === "here") {
      parts.push(
        can.length === 1
          ? `${can[0].title} here`
          : `${can[0].title} and ${can.length - 1} more here`,
      );
      continue;
    }
    const where =
      group.id.startsWith("docker:") && group.title.includes("@")
        ? `on ${group.title}`
        : `in ${group.title}`;
    const beside = can.filter((way) => way.id.includes(":beside:")).length;
    parts.push(
      beside > 0
        ? `${beside} ROS container${beside === 1 ? "" : "s"} ${where}`
        : `a new container ${where}`,
    );
  }
  if (parts.length > 0) return parts.join(" · ");
  return status.looking
    ? "Looking for ROS and Docker"
    : "No ROS or Docker found to start one with";
}

/** How often the engine is asked how the bridge started here is getting on. */
export const LAUNCH_POLL_MS = 400;
