"use client";

import dynamic from "next/dynamic";
import type { DataLink, SignalInfo } from "@/lib/datalink/client";
import type { PlotCursor } from "@/lib/scene/moment";

/** three.js is fetched the first time the scene is shown, so no other page carries it. */
const SceneView = dynamic(
  () => import("./scene-view").then((scene) => scene.SceneView),
  {
    ssr: false,
    loading: () => <div className="h-full border-l border-zinc-100" />,
  },
);

interface Props {
  link: DataLink;
  signals: readonly SignalInfo[];
  cursorRef: React.RefObject<PlotCursor | null>;
  playback: boolean;
  revision: number | null;
}

/** The Scene page beside the plots: the machine in 3D at the moment they show. */
export function ScenePanel(props: Props) {
  return <SceneView {...props} />;
}
