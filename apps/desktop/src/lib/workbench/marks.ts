/**
 * Which mark stands beside each thing the home screen lists, on its tile
 * (`src/components/ui/icon-tile.tsx`): what kind of source it is, and for a machine
 * whether it runs on this computer or is reached at an address, so a real robot and a
 * simulated one tell apart at a glance. Kept free of React so the rules can be tested.
 */

import type { SourceKind } from "@/lib/live/bridge";
import type { LaunchStatus } from "@/lib/live/launch";
import type { MachineRow } from "./home";

/** A mark on a tile: the app's own drawings, or a maker's mark. */
export type MarkKind =
  /** A viam-server reached at an address. */
  | "viam"
  /** The demo's made-up signals, which are Disrupt's own. */
  | "demo"
  /** A ROS bridge: foxglove_bridge or rosbridge. */
  | "ros"
  /** A recording opened from files or a server. */
  | "recording"
  /** Something run in Docker. */
  | "docker"
  /** Something run on this Mac. */
  | "apple"
  /** Something run on this Linux computer. */
  | "linux";

/** The mark of this computer's system. Disrupt runs on macOS and Linux only. */
function thisComputer(mac: boolean): MarkKind {
  return mac ? "apple" : "linux";
}

/**
 * A machine's mark: the demo's own, this computer's for one run here from a file,
 * and viam-server's for one reached at an address.
 */
export function machineMark(
  reach: MachineRow["reach"],
  mac: boolean,
): MarkKind {
  if (reach === "demo") return "demo";
  if (reach === "address") return "viam";
  return thisComputer(mac);
}

/** A source's mark: ROS's for either bridge, a recording's for files. */
export function sourceMark(kind: SourceKind): MarkKind {
  return kind === "files" ? "recording" : "ros";
}

/**
 * The mark beside starting a bridge here: Docker's when it runs in Docker (the
 * engine's way then begins `Docker`), ROS's when it runs under the ROS installed
 * here, and none when it cannot be started.
 */
export function launchMark(
  status: LaunchStatus | null,
  kind: LaunchStatus["kind"],
): MarkKind | null {
  if (!status) return null;
  const way =
    status.kind === kind && status.state !== "idle"
      ? status.way
      : (status.offers.find((offer) => offer.kind === kind && !offer.cannot)
          ?.way ?? null);
  if (way === null) return null;
  return /^docker\b/i.test(way) ? "docker" : "ros";
}
