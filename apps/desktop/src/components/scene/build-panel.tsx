"use client";

import { clsx } from "clsx";
import dynamic from "next/dynamic";
import { type CSSProperties, useState } from "react";
import { MorphLabel } from "@/components/ui/morph-label";
import {
  type Build,
  type GeometryConfig,
  type PartFrame,
  reshaped,
  SHAPE_TYPES,
  type ShapeConfig,
  type ShapeType,
  type Vec3,
  withGeometry,
  withOrientationType,
  withOrientationValue,
  withTranslation,
} from "@/lib/scene/build";
import {
  ORIENTATION_FIELDS,
  ORIENTATION_NAMES,
  type OrientationType,
} from "@/lib/scene/orientation";
import { OBSTACLE_KEY } from "@/lib/scene/tools";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "../ui/select";
import { FLOATING, FOCUS, NUMBER, PILL_BUTTON } from "../ui/styles";
import type { BuildMode } from "./use-build-mode";

/** The diff and Shiki behind it are fetched the first time a change is reviewed. */
const MultiFileDiff = dynamic(
  () => import("@pierre/diffs/react").then((diffs) => diffs.MultiFileDiff),
  {
    ssr: false,
    loading: () => <p className="text-zinc-500">Reading…</p>,
  },
);

/** Drawn as on the Configure page's History: one column, unchanged runs folded. */
const DIFF_OPTIONS = {
  diffStyle: "unified",
  disableFileHeader: true,
  overflow: "wrap",
  hunkSeparators: "line-info",
  themeType: "light",
  preferredHighlighter: "shiki-js",
} as const;

const DIFF_STYLE = {
  "--diffs-font-family": "var(--font-mono)",
  "--diffs-font-size": "12px",
  "--diffs-line-height": "20px",
} as CSSProperties;

const QUIET = `${PILL_BUTTON} px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 disabled:opacity-40`;
const STRONG = `${PILL_BUTTON} bg-zinc-900 px-3 font-medium text-white hover:bg-zinc-700 disabled:opacity-40`;

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

/**
 * Build mode's bar, under the toolbar: what is not saved, and adding an obstacle,
 * reviewing, discarding and saving. Shown while build mode is on, and after it is
 * left for as long as anything is not saved, so nothing waits unseen.
 */
export function BuildBar({
  mode,
  mac,
  onObstacle,
}: {
  mode: BuildMode;
  mac: boolean;
  onObstacle: () => void;
}) {
  const saveKey = mac ? "⌘S" : "Ctrl+S";
  const { count } = mode;
  return (
    <div
      data-testid="build-bar"
      data-unsaved={count}
      className="pointer-events-auto flex flex-col items-center gap-1.5"
    >
      <div
        className={`flex items-center gap-1 rounded-full bg-white/95 p-1 pl-3 text-[13px] ${FLOATING}`}
      >
        <span
          data-testid="build-unsaved"
          className={clsx(
            "pr-1 whitespace-nowrap",
            count > 0 ? "text-zinc-900" : "text-zinc-500",
          )}
        >
          {count > 0 && (
            <span
              aria-hidden
              className="mr-1.5 inline-block size-1.5 -translate-y-px rounded-full bg-zinc-900"
            />
          )}
          {count > 0
            ? `${plural(count, "change")} not saved`
            : "Nothing to save"}
        </span>
        {mode.on && (
          <button
            type="button"
            onClick={onObstacle}
            aria-keyshortcuts={OBSTACLE_KEY}
            title={`Add an obstacle where the view looks (${OBSTACLE_KEY})`}
            className={QUIET}
          >
            Add obstacle
          </button>
        )}
        {count > 0 && (
          <>
            <button
              type="button"
              aria-pressed={mode.review !== null}
              onClick={() => void mode.toggleReview()}
              title="Show what saving changes in the file"
              className={clsx(
                QUIET,
                mode.review && "bg-zinc-100 text-zinc-900",
              )}
            >
              Review
            </button>
            <button
              type="button"
              onClick={mode.discard}
              title="Drop every change not saved"
              className={QUIET}
            >
              Discard
            </button>
            <button
              type="button"
              disabled={mode.saving}
              onClick={() => void mode.save()}
              aria-keyshortcuts={mac ? "Meta+S" : "Control+S"}
              title={`Save every change to the configuration (${saveKey})`}
              className={STRONG}
            >
              <MorphLabel>{mode.saving ? "Saving" : "Save"}</MorphLabel>
            </button>
          </>
        )}
      </div>
    </div>
  );
}

/**
 * What build mode last said, done or trouble, at the top of the inspector's column,
 * with the way out of a change made elsewhere.
 */
export function BuildSaidView({ mode }: { mode: BuildMode }) {
  if (!mode.said) return null;
  return (
    <div
      data-testid="build-said"
      data-trouble={mode.said.trouble}
      className={clsx(
        `flex flex-col items-start gap-1 rounded-2xl bg-white/95 px-3 py-2.5 text-pretty ${FLOATING}`,
        mode.said.trouble ? "text-zinc-900" : "text-zinc-500",
      )}
    >
      <p>{mode.said.words}</p>
      {mode.conflict && (
        <button
          type="button"
          onClick={() => void mode.rebase()}
          title="Read the file again and keep these changes on it, to save"
          className={`${PILL_BUTTON} -ml-2.5 px-2.5 font-medium text-indigo-600 hover:bg-indigo-50`}
        >
          Put my changes on the new file
        </button>
      )}
    </div>
  );
}

/**
 * What saving would change in the file, as a diff, left of the inspector so neither
 * covers the other.
 */
export function BuildReviewView({ mode }: { mode: BuildMode }) {
  if (!mode.review) return null;
  return (
    <div
      data-testid="build-review"
      className={`pointer-events-auto max-h-[60vh] w-full max-w-[44rem] overflow-auto rounded-2xl bg-white p-2 ${FLOATING}`}
      style={DIFF_STYLE}
    >
      <MultiFileDiff
        oldFile={{ name: "config.json", contents: mode.review.before }}
        newFile={{ name: "config.json", contents: mode.review.after }}
        options={DIFF_OPTIONS}
        disableWorkerPool
      />
    </div>
  );
}

/**
 * A number typed exactly. Shown as saved; typed into, it takes the new number on
 * Enter or on leaving the field, and Escape puts the old one back. The arrows step it
 * by one, or ten with Shift.
 */
function NumberField({
  label,
  name = label,
  unit,
  value,
  onCommit,
  step = 1,
}: {
  label: string;
  /** What the field is called to the keyboard and to tests, where the label alone repeats. */
  name?: string;
  unit: string;
  value: number;
  onCommit: (value: number) => void;
  step?: number;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    if (draft === null) return;
    const n = Number(draft.replace("−", "-"));
    if (draft.trim() !== "" && Number.isFinite(n) && n !== value) onCommit(n);
    setDraft(null);
  };
  return (
    <label className="contents">
      <span className="text-zinc-500">{label}</span>
      <input
        type="text"
        inputMode="decimal"
        spellCheck={false}
        autoComplete="off"
        aria-label={name}
        data-field={name}
        value={draft ?? String(value)}
        onFocus={(event) => event.currentTarget.select()}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            commit();
          } else if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            setDraft(null);
            event.currentTarget.blur();
          } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
            event.preventDefault();
            const by = (event.shiftKey ? 10 : 1) * step;
            const from = Number((draft ?? String(value)).replace("−", "-"));
            const next =
              (Number.isFinite(from) ? from : value) +
              (event.key === "ArrowUp" ? by : -by);
            setDraft(null);
            onCommit(Number(next.toFixed(9)));
          }
        }}
        className={`h-6 w-full min-w-0 rounded-md bg-zinc-50 px-1.5 text-right text-[12px] text-zinc-900 hover:bg-zinc-100 focus:bg-white focus:ring-2 focus:ring-indigo-300 ${NUMBER} outline-none`}
      />
      <span className="w-6 text-zinc-500">{unit}</span>
    </label>
  );
}

const AXES: Array<keyof Vec3> = ["x", "y", "z"];

const _SELECT = `h-6 min-w-0 flex-1 rounded-md bg-zinc-50 px-1 text-[12px] text-zinc-900 hover:bg-zinc-100 ${FOCUS}`;

function Heading({ children }: { children: React.ReactNode }) {
  return (
    <p className="col-span-3 pt-1.5 text-xs text-zinc-500 first:pt-0">
      {children}
    </p>
  );
}

/** Each size a shape has, its name in the configuration and as read. */
const SIZES: Record<ShapeType, Array<{ key: string; label: string }>> = {
  box: [
    { key: "x", label: "x" },
    { key: "y", label: "y" },
    { key: "z", label: "z" },
  ],
  sphere: [{ key: "r", label: "radius" }],
  capsule: [
    { key: "r", label: "radius" },
    { key: "l", label: "length" },
  ],
};

/**
 * What build mode can change of the part selected, in exact numbers: its parent, where
 * it sits in that parent, its turn in the form the configuration writes it, and its
 * shape and where that sits from the frame. Each change shows in the scene at once and
 * is saved with the rest.
 */
export function BuildEditor({
  build,
  part,
  parents,
  changed,
  onChange,
  onParent,
  removable,
  confirming,
  onRemove,
  onConfirm,
  onKeep,
}: {
  build: Build;
  part: PartFrame;
  /** The frames it may hang from. */
  parents: readonly string[];
  /** Whether it differs from what is saved. */
  changed: boolean;
  onChange: (build: Build) => void;
  onParent: (parent: string) => void;
  removable: boolean;
  /** Whether taking it out is waiting to be confirmed. */
  confirming: boolean;
  onRemove: () => void;
  onConfirm: () => void;
  onKeep: () => void;
}) {
  const name = part.component;
  const type: OrientationType = part.orientation?.type ?? "ov_degrees";
  const orientation = part.orientation?.value ?? { x: 0, y: 0, z: 1, th: 0 };
  const geometry = part.geometry;
  const setGeometry = (next: GeometryConfig | null) =>
    onChange(withGeometry(build, name, next));
  const setShape = (shape: ShapeConfig) =>
    setGeometry({ shape, offset: geometry?.offset ?? { x: 0, y: 0, z: 0 } });

  return (
    <div
      data-testid="build-editor"
      data-changed={changed}
      className="flex flex-col gap-1 pt-1"
    >
      <div className="grid grid-cols-[auto_1fr_auto] items-center gap-x-2 gap-y-1">
        <Heading>
          {changed ? (
            <span className="text-zinc-900">
              <span
                aria-hidden
                className="mr-1.5 inline-block size-1.5 -translate-y-px rounded-full bg-zinc-900"
              />
              Not saved
            </span>
          ) : (
            "As saved"
          )}
        </Heading>
        <div className="contents">
          <span className="text-zinc-500">parent</span>
          <Select
            value={part.parent}
            onValueChange={(parent) => {
              if (parent) onParent(parent);
            }}
          >
            <SelectTrigger
              aria-label="Parent"
              variant="compact"
              className="col-span-2"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {parents.map((parent) => (
                <SelectItem key={parent} value={parent}>
                  {parent}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>

        <Heading>
          {part.parent === "world" ? "In the world" : `In ${part.parent}`}
        </Heading>
        {AXES.map((axis) => (
          <NumberField
            key={axis}
            label={axis}
            name={`Position ${axis}`}
            unit="mm"
            value={part.translation[axis]}
            onCommit={(value) =>
              onChange(withTranslation(build, name, axis, value))
            }
          />
        ))}

        <div className="contents">
          <span className="text-zinc-500">turn</span>
          <Select
            value={type}
            onValueChange={(next) => {
              if (next) onChange(withOrientationType(build, name, next));
            }}
            items={(Object.keys(ORIENTATION_NAMES) as OrientationType[]).map(
              (t) => ({ value: t, label: ORIENTATION_NAMES[t] }),
            )}
          >
            <SelectTrigger
              aria-label="Turn written as"
              variant="compact"
              className="col-span-2"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {(Object.keys(ORIENTATION_NAMES) as OrientationType[]).map(
                (t) => (
                  <SelectItem key={t} value={t}>
                    {ORIENTATION_NAMES[t]}
                  </SelectItem>
                ),
              )}
            </SelectContent>
          </Select>
        </div>
        {ORIENTATION_FIELDS[type].map((field) => (
          <NumberField
            key={field.key}
            label={field.label}
            name={`Turn ${field.label}`}
            unit={field.unit}
            step={field.unit === "°" ? 1 : field.unit === "rad" ? 0.01 : 0.1}
            value={
              orientation[field.key] ??
              orientation[
                Object.keys(orientation).find(
                  (k) => k.toLowerCase() === field.key,
                ) ?? field.key
              ] ??
              0
            }
            onCommit={(value) =>
              onChange(
                withOrientationValue(
                  build,
                  name,
                  Object.keys(orientation).find(
                    (k) => k.toLowerCase() === field.key,
                  ) ?? field.key,
                  value,
                ),
              )
            }
          />
        ))}

        {!part.jointed && (
          <>
            <div className="contents">
              <span className="text-zinc-500">shape</span>
              <Select<string>
                value={geometry?.shape.type ?? "none"}
                onValueChange={(kind) => {
                  if (kind === null) return;
                  if (kind === "none") setGeometry(null);
                  else
                    setShape(
                      reshaped(geometry?.shape ?? null, kind as ShapeType),
                    );
                }}
              >
                <SelectTrigger
                  aria-label="Shape"
                  variant="compact"
                  className="col-span-2"
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {!part.obstacle && <SelectItem value="none">none</SelectItem>}
                  {SHAPE_TYPES.map((kind) => (
                    <SelectItem key={kind} value={kind}>
                      {kind}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
            {geometry &&
              SIZES[geometry.shape.type].map(({ key, label }) => (
                <NumberField
                  key={key}
                  label={label}
                  name={`Size ${label}`}
                  unit="mm"
                  value={
                    (geometry.shape as unknown as Record<string, number>)[
                      key
                    ] ?? 0
                  }
                  onCommit={(value) =>
                    setShape({
                      ...geometry.shape,
                      [key]: Math.max(0, value),
                    } as ShapeConfig)
                  }
                />
              ))}
            {geometry && (
              <>
                <Heading>Its centre, from the frame</Heading>
                {AXES.map((axis) => (
                  <NumberField
                    key={axis}
                    label={axis}
                    name={`Centre ${axis}`}
                    unit="mm"
                    value={geometry.offset[axis]}
                    onCommit={(value) =>
                      setGeometry({
                        ...geometry,
                        offset: { ...geometry.offset, [axis]: value },
                      })
                    }
                  />
                ))}
              </>
            )}
          </>
        )}
      </div>

      {removable &&
        (confirming ? (
          <div
            data-testid="build-remove-confirm"
            className="flex flex-col gap-1.5 pt-1.5"
          >
            <p className="text-xs text-pretty text-zinc-900">
              Take {name} out of the configuration? It goes when you save.
            </p>
            <div className="flex gap-1">
              <button
                type="button"
                // biome-ignore lint/a11y/noAutofocus: Enter confirms what Delete asked
                autoFocus
                onClick={onConfirm}
                className={`${PILL_BUTTON} bg-red-600 px-3 font-medium text-white hover:bg-red-700`}
              >
                Take out
              </button>
              <button
                type="button"
                onClick={onKeep}
                title="Keep it (Escape)"
                className={QUIET}
              >
                Keep
              </button>
            </div>
          </div>
        ) : (
          <button
            type="button"
            onClick={onRemove}
            aria-keyshortcuts="Delete"
            title="Take this obstacle out (Delete)"
            className={`${QUIET} -ml-2.5 self-start`}
          >
            Take out
          </button>
        ))}
    </div>
  );
}
