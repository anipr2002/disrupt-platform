"use client";

import dynamic from "next/dynamic";
import type {
  DataLink,
  MachineFrames,
  SignalInfo,
} from "@/lib/datalink/client";
import type { PlotCursor } from "@/lib/scene/moment";
import type { ChooseBase } from "@/lib/scene/use-base-choices";
import type { View } from "../trace-panel/view";

/** three.js is fetched the first time the scene is shown, so no other page carries it. */
const SceneView = dynamic(
  () => import("./scene-view").then((scene) => scene.SceneView),
  {
    ssr: false,
    loading: () => <div className="flex-1" />,
  },
);

interface Props {
  link: DataLink;
  signals: readonly SignalInfo[];
  /** The moment the scene shows, written by its strip of time. */
  cursorRef: React.RefObject<PlotCursor | null>;
  /** The view in time the timeline's plots share. */
  viewRef: React.RefObject<View>;
  playback: boolean;
  revision: number | null;
  /** What places each base, live; null for a recording played back. */
  placing: MachineFrames | null;
  onPlaceBase: ChooseBase;
  /** The machine connected, by its address; null for a recording or with none. */
  machine: string | null;
  /** Arms whose drivers refuse every move, such as a humanoid's body. */
  readOnly?: readonly string[];
  /** Arms this app sends small steps, since their drivers ignore the speed limit. */
  paced?: readonly string[];
  /** Components drawn from their maker's meshes, with the set each takes. */
  meshes?: readonly (readonly [string, string])[];
}

/**
 * The Scene page: the machine in 3D, a page of its own beside the sidebar, at the
 * moment the timeline's cursor is on.
 */
export function ScenePage(props: Props) {
  return <SceneView {...props} />;
}
