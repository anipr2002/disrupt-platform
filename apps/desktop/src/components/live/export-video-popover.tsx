"use client";

import { Popover } from "@base-ui/react/popover";
import { clsx } from "clsx";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { DataLink } from "@/lib/datalink/client";
import { inDesktop } from "@/lib/live/open-files";
import type { SourceSession } from "@/lib/live/panel-data";
import { elapsedShape } from "@/lib/live/playback-time";
import {
  countText,
  isWholePath,
  sizeText,
  tookText,
} from "@/lib/timeline/export";
import { type RangeNs, rangeWords } from "@/lib/timeline/range";
import { browserWindow } from "@/lib/video-export/capture";
import {
  firstSize,
  frameCount,
  RATES,
  sizesFor,
  type VideoFormat,
  type VideoSize,
  videoPath,
  withFormat,
} from "@/lib/video-export/frames";
import type { VideoJob } from "@/lib/video-export/job";
import {
  doneShare,
  failedOnExisting,
  isUnderWay,
  underWayText,
  type VideoExportState,
} from "@/lib/video-export/state";
import { MorphLabel } from "../ui/morph-label";
import { FLOATING, FOCUS, NUMBER, PILL_BUTTON, PRESS } from "../ui/styles";

const POPUP = `w-[26rem] max-w-[calc(100vw-1rem)] origin-(--transform-origin) rounded-2xl bg-white p-3 text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-[cubic-bezier(0.23,1,0.32,1)] data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 data-instant:transition-none motion-reduce:transition-none ${FLOATING}`;
const PRIMARY = `h-8 shrink-0 rounded-full bg-zinc-900 px-3 font-medium text-white hover:bg-zinc-700 disabled:opacity-60 ${PRESS} ${FOCUS}`;
const QUIET = `h-8 shrink-0 rounded-full px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${PRESS} ${FOCUS}`;

/** The dashboard a video is made of: its outermost grid of panels. */
const DASHBOARD = '[data-testid="dashboard-grid"]';
const dashboardElement = () =>
  document.querySelector<HTMLElement>(DASHBOARD) ?? null;

/** The file's name, from its whole path. */
const nameOf = (path: string) => path.slice(path.lastIndexOf("/") + 1);

/**
 * Exporting the range as a video: the dashboard as laid out, drawn frame by frame as
 * the recording is stepped through the range, written by the engine to an MP4 (H.264,
 * through Cisco's OpenH264, fetched on the first) or a GIF. Summoned from the range's
 * menu or the palette, and floating over the range on the playback bar.
 *
 * The window draws every frame, so the export goes on while the popover is shut (the
 * page keeps it, `job`) but needs the window shown. Cancelling leaves nothing behind.
 */
export function ExportVideoPopover({
  link,
  session,
  job,
  open,
  onOpenChange,
  anchor,
  rangeRef,
  startNs,
  endNs,
  paths,
}: {
  link: DataLink;
  session: SourceSession;
  job: VideoJob;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  anchor: React.RefObject<HTMLElement | null>;
  rangeRef: React.RefObject<RangeNs | null>;
  startNs: bigint;
  endNs: bigint;
  paths: readonly string[];
}) {
  return (
    <Popover.Root open={open} onOpenChange={onOpenChange}>
      <Popover.Portal>
        <Popover.Positioner
          anchor={anchor}
          side="top"
          align="end"
          sideOffset={8}
          collisionPadding={8}
          className="z-50"
        >
          <Popover.Popup data-testid="video-popup" className={POPUP}>
            <VideoForm
              link={link}
              session={session}
              job={job}
              range={rangeRef.current}
              rangeRef={rangeRef}
              startNs={startNs}
              endNs={endNs}
              paths={paths}
            />
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

function VideoForm({
  link,
  session,
  job,
  range,
  rangeRef,
  startNs,
  endNs,
  paths,
}: {
  link: DataLink;
  session: SourceSession;
  job: VideoJob;
  range: RangeNs | null;
  rangeRef: React.RefObject<RangeNs | null>;
  startNs: bigint;
  endNs: bigint;
  paths: readonly string[];
}) {
  const desktop = inDesktop();
  const { state, cost } = useSyncExternalStore(job.subscribe, job.get, job.get);
  const running = isUnderWay(state);
  const [format, setFormat] = useState<VideoFormat>("mp4");
  const [fps, setFps] = useState(RATES.mp4.chosen);
  // The dashboard's size as the popover opened; the video keeps its shape.
  const [shown] = useState(() => {
    const box = dashboardElement()?.getBoundingClientRect();
    return box ? { width: box.width, height: box.height } : null;
  });
  const sizes = shown ? sizesFor(shown.width, shown.height, format) : [];
  const [sizeId, setSizeId] = useState(
    () => firstSize(sizes, "mp4")?.id ?? null,
  );
  const size: VideoSize | null =
    sizes.find((s) => s.id === sizeId) ?? firstSize(sizes, format);
  const [path, setPath] = useState(() =>
    range ? videoPath(paths, range, startNs, "mp4") : "",
  );
  const [problem, setProblem] = useState<string | null>(null);
  const pathRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const field = pathRef.current;
    if (field) field.scrollLeft = field.scrollWidth;
  }, []);

  // What was said of what was asked before goes once anything is changed.
  const changed = () => {
    job.clear();
    setProblem(null);
  };
  const choose = (next: VideoFormat) => {
    changed();
    setFormat(next);
    setFps(RATES[next].chosen);
    setSizeId(
      firstSize(shown ? sizesFor(shown.width, shown.height, next) : [], next)
        ?.id ?? null,
    );
    setPath((was) => withFormat(was, next));
  };

  const start = (to: string, replace: boolean) => {
    const now = rangeRef.current;
    if (!now || !size) return;
    setProblem(null);
    const back = session.playbackNow()?.atNs ?? null;
    const window = browserWindow(
      dashboardElement,
      session,
      size.width,
      size.height,
    );
    void job
      .start(link, window, {
        path: to,
        format,
        width: size.width,
        height: size.height,
        fps,
        range: now,
        replace,
      })
      .then(() => {
        // The playhead goes back to where it was before the export stepped it.
        if (back === null) return;
        return link.playback({ seekNs: back }).then(({ playback, epoch }) => {
          session.notePlayback(playback);
          session.noteEpoch(epoch);
        });
      })
      .catch(() => {});
  };

  const submit = () => {
    if (desktop) {
      void import("@tauri-apps/plugin-dialog")
        .then(({ save }) =>
          save({
            title: "Export the range as a video",
            defaultPath: path,
            filters: [
              format === "mp4"
                ? { name: "MP4", extensions: ["mp4"] }
                : { name: "GIF", extensions: ["gif"] },
            ],
          }),
        )
        .then((chosenPath) => {
          if (chosenPath === null) return;
          setPath(chosenPath);
          start(chosenPath, true);
        })
        .catch((error: unknown) =>
          setProblem(error instanceof Error ? error.message : String(error)),
        );
      return;
    }
    if (!isWholePath(path)) {
      setProblem("Give the whole path of the file to write, from /");
      return;
    }
    start(path.trim(), false);
  };

  const shape = elapsedShape(endNs - startNs);
  const words = range ? rangeWords(range, startNs, shape) : null;
  const unit = shape === "s" ? " s" : "";
  const frames = range ? frameCount(range, fps) : 0;

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        if (!running) submit();
      }}
    >
      <Popover.Title className="font-medium tracking-tighter">
        Export the range as a video
      </Popover.Title>
      {words && (
        <p className="mt-1 text-xs text-pretty text-zinc-500">
          <span className={`text-zinc-900 ${NUMBER}`}>
            {words.from}–{words.to}
          </span>
          {unit},{" "}
          <span className={`text-zinc-900 ${NUMBER}`}>{words.length}</span>
          {unit} long, the dashboard as laid out. Keep this window shown while
          it is made.
        </p>
      )}
      {!shown && (
        <p role="alert" className="mt-2 text-xs text-red-600">
          There is no dashboard shown to make a video of.
        </p>
      )}

      <fieldset className="mt-3 flex flex-col gap-2" disabled={running}>
        <Choices label="Format">
          {(["mp4", "gif"] as const).map((f) => (
            <Choice
              key={f}
              on={format === f}
              testId={`video-format-${f}`}
              onClick={() => choose(f)}
            >
              {f === "mp4" ? "MP4" : "GIF"}
            </Choice>
          ))}
        </Choices>
        <Choices label="Size">
          {sizes.map((s) => (
            <Choice
              key={s.id}
              on={size?.id === s.id}
              testId={`video-size-${s.id}`}
              title={`${s.width} × ${s.height}`}
              onClick={() => {
                changed();
                setSizeId(s.id);
              }}
            >
              {s.label}
            </Choice>
          ))}
        </Choices>
        <Choices label="Frames a second">
          {RATES[format].offered.map((rate) => (
            <Choice
              key={rate}
              on={fps === rate}
              testId={`video-fps-${rate}`}
              onClick={() => {
                changed();
                setFps(rate);
              }}
            >
              <span className={NUMBER}>{rate}</span>
            </Choice>
          ))}
        </Choices>
        {size && (
          <p className="text-xs text-zinc-500" data-testid="video-summary">
            <span className={`text-zinc-900 ${NUMBER}`}>
              {size.width} × {size.height}
            </span>
            ,{" "}
            <span className={`text-zinc-900 ${NUMBER}`}>
              {countText(frames)}
            </span>{" "}
            {frames === 1 ? "frame" : "frames"}
          </p>
        )}
      </fieldset>

      {!desktop && (
        <input
          data-testid="video-path"
          aria-label="File to write"
          value={path}
          disabled={running}
          autoComplete="off"
          spellCheck={false}
          ref={pathRef}
          onChange={(event) => {
            changed();
            setPath(event.target.value);
          }}
          className={`mt-3 h-8 w-full rounded-2xl bg-zinc-100 px-3 text-zinc-900 placeholder:text-zinc-400 disabled:text-zinc-500 ${FOCUS}`}
        />
      )}

      <Progress state={state} msPerFrame={cost ? totalMs(cost) : null} />

      <div className="mt-3 flex items-center justify-end gap-2">
        {problem === null && failedOnExisting(state) && !desktop && (
          <button
            type="button"
            data-testid="video-replace"
            className={QUIET}
            onClick={() => start(path.trim(), true)}
          >
            Replace it
          </button>
        )}
        {running && (
          <button
            type="button"
            data-testid="video-cancel"
            className={QUIET}
            onClick={() => job.cancel()}
          >
            Cancel
          </button>
        )}
        <button
          type="submit"
          data-testid="video-start"
          disabled={running || !range || !size}
          className={PRIMARY}
        >
          <MorphLabel>{running ? "Exporting" : "Export"}</MorphLabel>
        </button>
      </div>
      {problem && (
        <p role="alert" className="mt-2 text-xs text-red-600">
          {problem}
        </p>
      )}
    </form>
  );
}

const totalMs = (cost: {
  stepMs: number;
  settleMs: number;
  paintMs: number;
  sendMs: number;
}) => cost.stepMs + cost.settleMs + cost.paintMs + cost.sendMs;

/** A row of pills, one of which is chosen. */
function Choices({
  label,
  children,
}: {
  label: string;
  children: React.ReactNode;
}) {
  return (
    <fieldset className="flex items-center gap-1">
      <legend className="float-left w-28 shrink-0 text-xs text-zinc-500">
        {label}
      </legend>
      <div className="flex min-w-0 flex-wrap gap-1">{children}</div>
    </fieldset>
  );
}

function Choice({
  on,
  testId,
  title,
  onClick,
  children,
}: {
  on: boolean;
  testId: string;
  title?: string;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      aria-pressed={on}
      data-testid={testId}
      title={title}
      onClick={onClick}
      className={clsx(
        PILL_BUTTON,
        "px-2.5",
        on
          ? "bg-zinc-100 text-zinc-900"
          : "text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900",
      )}
    >
      {children}
    </button>
  );
}

/** How far the video has got, or how it ended. */
function Progress({
  state,
  msPerFrame,
}: {
  state: VideoExportState;
  msPerFrame: number | null;
}) {
  if (state.state === "idle") return null;
  if (isUnderWay(state)) {
    const share = doneShare(state);
    return (
      <div
        data-testid="video-progress"
        data-state={state.state}
        className="mt-3"
      >
        <div className="h-1 overflow-hidden rounded-full bg-zinc-100">
          <div
            className="h-full rounded-full bg-indigo-500"
            style={{ width: `${Math.floor(share * 100)}%` }}
          />
        </div>
        <p className="mt-1.5 flex gap-1 text-xs text-zinc-500">
          <span className={`text-zinc-900 ${NUMBER}`}>
            {underWayText(state)}
          </span>
          {msPerFrame !== null && (
            <span className="ml-auto">
              <span
                className={`inline-block w-[5ch] text-right text-zinc-900 ${NUMBER}`}
              >
                {Math.round(msPerFrame)}
              </span>{" "}
              ms a frame
            </span>
          )}
        </p>
      </div>
    );
  }
  if (state.state === "done") {
    const [size, unit] = sizeText(state.fileBytes);
    const [took, tookUnit] = tookText(state.tookMs);
    return (
      <div
        data-testid="video-progress"
        data-state="done"
        data-path={state.path}
        data-frames={state.frames}
        className="mt-3 text-xs text-zinc-500"
      >
        <p className="text-pretty">
          Wrote{" "}
          <span className={`text-zinc-900 ${NUMBER}`}>
            {countText(state.frames)}
          </span>{" "}
          {state.frames === 1 ? "frame" : "frames"},{" "}
          <span className={`text-zinc-900 ${NUMBER}`}>{size}</span> {unit}, in{" "}
          <span className={`text-zinc-900 ${NUMBER}`}>{took}</span> {tookUnit}.
        </p>
        <p className="mt-1 truncate text-zinc-900" title={state.path}>
          {nameOf(state.path)}
        </p>
      </div>
    );
  }
  if (state.state === "cancelled")
    return (
      <p
        data-testid="video-progress"
        data-state="cancelled"
        className="mt-3 text-xs text-zinc-500"
      >
        Cancelled. Nothing was left behind.
      </p>
    );
  return (
    <p
      role="alert"
      data-testid="video-progress"
      data-state="failed"
      className="mt-3 text-xs text-pretty text-red-600"
    >
      {state.problem}
    </p>
  );
}
