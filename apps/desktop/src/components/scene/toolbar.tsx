"use client";

import { clsx } from "clsx";
import { SlidingThumb } from "@/components/ui/sliding-thumb";
import type { Readout } from "@/lib/scene/inspect";
import type { SceneTool } from "@/lib/scene/tools";
import { BUILD_KEY, MOVE_KEY, TOOL_KEYS } from "@/lib/scene/tools";
import { CodeScanerIcon } from "../icons/bulk/code-scaner";
import { SquareListIcon } from "../icons/bulk/square-list";
import { FLOATING, FOCUS, PRESS } from "../ui/styles";
import { WORLD_TREE_ID } from "./world-tree";

interface Props {
  tool: SceneTool;
  onTool: (tool: SceneTool) => void;
  axes: boolean;
  onAxes: () => void;
  grid: boolean;
  onGrid: () => void;
  readout: Readout;
  onReadout: () => void;
  snap: boolean;
  onSnap: () => void;
  /** Whether build mode is on. */
  building?: boolean;
  /** Turns build mode on or off; null where nothing can be changed, as in a recording. */
  onBuild?: (() => void) | null;
  /**
   * Whether move mode is on for the selected arm; null hides its switch, as when
   * nothing selected is an arm or on one, or for a recording.
   */
  moveArm?: boolean | null;
  /** Set while build mode has changes not saved, which move mode waits for. */
  moveArmBlocked?: boolean;
  onMoveArm?: () => void;
  treeShown: boolean;
  /** `fromKeyboard` when pressed with Enter or Space, so the tree appears at once. */
  onTree: (fromKeyboard: boolean) => void;
  onFit: () => void;
  mac: boolean;
}

const TOOLS: Array<{ tool: SceneTool; label: string; does: string }> = [
  { tool: "select", label: "Select", does: "Select a frame or shape" },
  {
    tool: "measure",
    label: "Measure",
    does: "Measure between two frames or shapes",
  },
  { tool: "translate", label: "Move", does: "Move the selected frame" },
  { tool: "rotate", label: "Turn", does: "Turn the selected frame" },
];

/** A word on a pill, indigo while on. */
/**
 * A toolbar pill. One of a group whose choice a `SlidingThumb` draws (`thumbed`) has
 * no tint of its own when on: the thumb under it is the tint.
 */
function pill(on: boolean, thumbed = false) {
  return clsx(
    "relative flex h-7 items-center rounded-full px-2.5 text-[13px] whitespace-nowrap after:absolute after:inset-x-0 after:-inset-y-1.5",
    PRESS,
    FOCUS,
    on
      ? clsx("text-indigo-600", !thumbed && "bg-indigo-50")
      : "text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900",
  );
}

function Divider() {
  return <span aria-hidden className="mx-0.5 h-4 w-px bg-zinc-200" />;
}

/**
 * The Scene's tools, floating over the top of the view: what a click does (select,
 * measure, move, turn), going to what is selected, the frames' axes and the grid, and
 * whether numbers are given in the world or the parent's frame. Each says its key.
 */
export function SceneToolbar({
  tool,
  onTool,
  axes,
  onAxes,
  grid,
  onGrid,
  readout,
  onReadout,
  snap,
  onSnap,
  building = false,
  onBuild = null,
  moveArm = null,
  moveArmBlocked = false,
  onMoveArm,
  treeShown,
  onTree,
  onFit,
  mac,
}: Props) {
  const moving = tool === "translate" || tool === "rotate";
  const treeKey = mac ? "⌘B" : "Ctrl+B";
  return (
    <div
      role="toolbar"
      aria-label="Scene tools"
      data-testid="scene-toolbar"
      className={`pointer-events-auto flex items-center gap-0.5 rounded-full bg-white/95 p-1 ${FLOATING}`}
    >
      <button
        type="button"
        aria-label={treeShown ? "Hide the World tree" : "Show the World tree"}
        aria-expanded={treeShown}
        aria-controls={WORLD_TREE_ID}
        aria-keyshortcuts={mac ? "Meta+B" : "Control+B"}
        title={`${treeShown ? "Hide" : "Show"} the World tree (${treeKey})`}
        onClick={(event) => onTree(event.detail === 0)}
        className={clsx(
          "relative grid size-7 place-items-center rounded-full after:absolute after:-inset-y-1.5 after:inset-x-0",
          PRESS,
          FOCUS,
          treeShown
            ? "text-zinc-700 hover:bg-zinc-100"
            : "text-zinc-400 hover:bg-zinc-100 hover:text-zinc-700",
        )}
      >
        <SquareListIcon className="size-4" />
      </button>
      <Divider />
      <span className="relative isolate flex items-center">
        <SlidingThumb on={tool} look="tint" />
        {TOOLS.map(({ tool: one, label, does }) => (
          <button
            key={one}
            type="button"
            data-tool={one}
            aria-pressed={tool === one}
            aria-keyshortcuts={TOOL_KEYS[one]}
            title={`${does} (${TOOL_KEYS[one]})`}
            onClick={() => onTool(one)}
            className={pill(tool === one, true)}
          >
            {label}
          </button>
        ))}
      </span>
      {moving && (
        <button
          type="button"
          data-testid="scene-snap"
          aria-pressed={snap}
          aria-keyshortcuts="S"
          title="Snap to 10 mm and 15° (S)"
          onClick={onSnap}
          className={pill(snap)}
        >
          Snap
        </button>
      )}
      {/* The two modes, of which one at most is on: move an arm, or build. */}
      {(moveArm !== null || onBuild) && <Divider />}
      {moveArm !== null && (
        <button
          type="button"
          data-testid="scene-move-arm"
          aria-pressed={moveArm}
          aria-keyshortcuts={MOVE_KEY}
          aria-disabled={moveArmBlocked || undefined}
          title={
            moveArmBlocked
              ? "Save or discard build mode's changes first: a move is planned for the machine as it is saved"
              : `Move the arm's end to a pose, then plan and run the move (${MOVE_KEY})`
          }
          onClick={moveArmBlocked ? undefined : onMoveArm}
          className={clsx(
            pill(moveArm),
            // Still hovered for its tooltip, which says why it waits.
            "aria-disabled:cursor-default aria-disabled:text-zinc-300 aria-disabled:hover:bg-transparent aria-disabled:hover:text-zinc-300 aria-disabled:active:scale-100",
          )}
        >
          Move arm
        </button>
      )}
      {onBuild && (
        <button
          type="button"
          data-testid="scene-build"
          aria-pressed={building}
          aria-keyshortcuts={BUILD_KEY}
          title={`${building ? "Leave build mode" : "Build: place and shape frames and obstacles, then save them to the configuration"} (${BUILD_KEY})`}
          onClick={onBuild}
          className={pill(building)}
        >
          Build
        </button>
      )}
      <Divider />
      <button
        type="button"
        data-testid="scene-axes"
        aria-pressed={axes}
        aria-keyshortcuts="A"
        title="Show every frame's axes (A)"
        onClick={onAxes}
        className={pill(axes)}
      >
        Axes
      </button>
      <button
        type="button"
        data-testid="scene-grid"
        aria-pressed={grid}
        aria-keyshortcuts="G"
        title="Show the grid on the ground (G)"
        onClick={onGrid}
        className={pill(grid)}
      >
        Grid
      </button>
      <Divider />
      <button
        type="button"
        data-testid="scene-readout"
        data-readout={readout}
        aria-keyshortcuts="L"
        title="Give numbers in the world or in the parent's frame (L)"
        onClick={onReadout}
        className={pill(false)}
      >
        <span className={readout === "world" ? "text-zinc-900" : undefined}>
          World
        </span>
        <span aria-hidden className="px-1 text-zinc-300">
          /
        </span>
        <span className={readout === "parent" ? "text-zinc-900" : undefined}>
          Parent
        </span>
      </button>
      <Divider />
      <button
        type="button"
        data-testid="scene-fit"
        aria-label="Fit the view"
        aria-keyshortcuts="F"
        title="Fit the view to what is selected, or to everything (F)"
        onClick={onFit}
        className={clsx(
          "relative grid size-7 place-items-center rounded-full text-zinc-400 after:absolute after:-inset-y-1.5 after:inset-x-0 hover:bg-zinc-100 hover:text-zinc-700",
          PRESS,
          FOCUS,
        )}
      >
        <CodeScanerIcon className="size-4" />
      </button>
    </div>
  );
}
