"use client";

import { Popover } from "@base-ui/react/popover";
import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";
import type { DataLink } from "@/lib/datalink/client";
import { inDesktop } from "@/lib/live/open-files";
import { elapsedShape } from "@/lib/live/playback-time";
import {
  countText,
  type ExportState,
  exportPath,
  failedOnExisting,
  isWholePath,
  percentText,
  sizeText,
  tookText,
  topicsToAsk,
} from "@/lib/timeline/export";
import { type RangeNs, rangeWords } from "@/lib/timeline/range";
import { CheckIcon } from "../icons/bulk/check";
import { InlineCode } from "../ui/inline-code";
import { MorphLabel } from "../ui/morph-label";
import { FLOATING, FOCUS, NUMBER, PILL_BUTTON, PRESS } from "../ui/styles";

const POPUP = `w-[26rem] max-w-[calc(100vw-1rem)] origin-(--transform-origin) rounded-2xl bg-white p-3 text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-[cubic-bezier(0.23,1,0.32,1)] data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 data-instant:transition-none motion-reduce:transition-none ${FLOATING}`;
const PRIMARY = `h-8 shrink-0 rounded-full bg-zinc-900 px-3 font-medium text-white hover:bg-zinc-700 disabled:opacity-60 ${PRESS} ${FOCUS}`;
const QUIET = `h-8 shrink-0 rounded-full px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${PRESS} ${FOCUS}`;

/** How often the engine is asked how far an export has got, while one is written. */
const POLL_MS = 100;

/** The file's name, from its whole path. */
const nameOf = (path: string) => path.slice(path.lastIndexOf("/") + 1);

/**
 * Exporting the range: the stretch chosen on the timeline written by the engine to a new
 * MCAP file, with every topic or those chosen, beside the recording unless another place
 * is chosen. The recording itself is never written to. Summoned from the range's menu,
 * the palette or Shift-Command-E, and floating over the range on the playback bar.
 *
 * In the desktop app the system's save dialog says where; in a browser, where no dialog
 * can give the engine a place on this computer, the path is typed. While it is written
 * the popover shows how far it has got and can cancel it, which leaves nothing at the
 * destination; closed, the export goes on, and opening it again shows it.
 */
export function ExportPopover({
  link,
  open,
  onOpenChange,
  anchor,
  rangeRef,
  startNs,
  endNs,
  paths,
  topics,
}: {
  link: DataLink;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** What it floats over: the range on the playback bar. */
  anchor: React.RefObject<HTMLElement | null>;
  /** The range chosen, read when the popover opens and when the export starts. */
  rangeRef: React.RefObject<RangeNs | null>;
  /** The recording's start and end. */
  startNs: bigint;
  endNs: bigint;
  /** The files open, the first of which the copy is put beside. */
  paths: readonly string[];
  /** The topics the copy can hold, in order. */
  topics: readonly string[];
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
          <Popover.Popup data-testid="export-popup" className={POPUP}>
            <ExportForm
              link={link}
              range={rangeRef.current}
              rangeRef={rangeRef}
              startNs={startNs}
              endNs={endNs}
              paths={paths}
              topics={topics}
            />
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

/** What is exported and where, how far it has got, and how it ended. */
function ExportForm({
  link,
  range,
  rangeRef,
  startNs,
  endNs,
  paths,
  topics,
}: {
  link: DataLink;
  /** The range as it was when the popover opened, to say what will be written. */
  range: RangeNs | null;
  rangeRef: React.RefObject<RangeNs | null>;
  startNs: bigint;
  endNs: bigint;
  paths: readonly string[];
  topics: readonly string[];
}) {
  const desktop = inDesktop();
  const [every, setEvery] = useState(true);
  const [chosen, setChosen] = useState<ReadonlySet<string>>(
    () => new Set(topics),
  );
  const [path, setPath] = useState(() =>
    range ? exportPath(paths, range, startNs) : "",
  );
  const [job, setJob] = useState<ExportState>({ state: "idle" });
  const [problem, setProblem] = useState<string | null>(null);
  const writing = job.state === "writing";
  // A failure or a cancel said of what was asked before goes once anything is changed,
  // so it is never read as said of what is asked now.
  const changed = () => {
    if (job.state === "failed" || job.state === "cancelled")
      setJob({ state: "idle" });
    setProblem(null);
  };
  // The path's end, the file's name, is what is read first.
  const pathRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const field = pathRef.current;
    if (field) field.scrollLeft = field.scrollWidth;
  }, []);

  // An export started earlier, still being written or just ended, shows at once.
  useEffect(() => {
    let current = true;
    link
      .exportState()
      .then((state) => {
        if (current) setJob(state);
      })
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [link]);

  // How far it has got, while it is written.
  useEffect(() => {
    if (!writing) return;
    let current = true;
    const timer = setInterval(() => {
      link
        .exportState()
        .then((state) => {
          if (current) setJob(state);
        })
        .catch(() => {});
    }, POLL_MS);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [link, writing]);

  const fail = (error: unknown) =>
    setProblem(error instanceof Error ? error.message : String(error));

  const start = (to: string, replace: boolean) => {
    const now = rangeRef.current;
    if (!now) return;
    setProblem(null);
    link
      .exportRange({
        path: to,
        rangeNs: [now.fromNs, now.toNs],
        topics: every ? null : topicsToAsk(topics, chosen),
        replace,
      })
      .then(setJob)
      .catch(fail);
  };

  const submit = () => {
    if (desktop) {
      // The dialog asks before replacing a file, so the engine may replace it.
      void import("@tauri-apps/plugin-dialog")
        .then(({ save }) =>
          save({
            title: "Export the range",
            defaultPath: path,
            filters: [{ name: "MCAP", extensions: ["mcap"] }],
          }),
        )
        .then((chosenPath) => {
          if (chosenPath === null) return;
          setPath(chosenPath);
          start(chosenPath, true);
        })
        .catch(fail);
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
  const none = !every && topicsToAsk(topics, chosen)?.length === 0;

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        if (!writing) submit();
      }}
    >
      <Popover.Title className="font-medium tracking-tighter">
        Export the range
      </Popover.Title>
      {words && (
        <p className="mt-1 text-xs text-pretty text-zinc-500">
          <span className={`text-zinc-900 ${NUMBER}`}>
            {words.from}–{words.to}
          </span>
          {unit},{" "}
          <span className={`text-zinc-900 ${NUMBER}`}>{words.length}</span>
          {unit} long, to a new MCAP file. The recording is not changed.
        </p>
      )}

      <fieldset className="mt-3" disabled={writing}>
        <legend className="sr-only">Topics</legend>
        <div className="flex items-center gap-1">
          <TopicsChoice
            on={every}
            testId="export-every"
            onClick={() => {
              changed();
              setEvery(true);
            }}
          >
            Every topic{" "}
            <span className={`text-zinc-400 ${NUMBER}`}>{topics.length}</span>
          </TopicsChoice>
          <TopicsChoice
            on={!every}
            testId="export-choose"
            onClick={() => {
              changed();
              setEvery(false);
            }}
          >
            Choose
            {!every && (
              <span className={`ml-1 text-zinc-400 ${NUMBER}`}>
                {topicsToAsk(topics, chosen)?.length ?? topics.length}
              </span>
            )}
          </TopicsChoice>
          {!every && (
            <span className="ml-auto flex gap-0.5">
              <button
                type="button"
                className={`${QUIET} h-7 text-xs`}
                onClick={() => {
                  changed();
                  setChosen(new Set(topics));
                }}
              >
                All
              </button>
              <button
                type="button"
                className={`${QUIET} h-7 text-xs`}
                onClick={() => {
                  changed();
                  setChosen(new Set());
                }}
              >
                None
              </button>
            </span>
          )}
        </div>
        {!every && (
          <ul
            data-testid="export-topics"
            className="-mx-1 mt-1.5 max-h-48 overflow-y-auto overscroll-contain"
          >
            {topics.map((topic) => {
              const on = chosen.has(topic);
              return (
                <li key={topic}>
                  <label
                    data-testid="export-topic"
                    data-topic={topic}
                    className="flex h-7 cursor-pointer items-center gap-2 rounded-lg px-1.5 hover:bg-zinc-50 has-focus-visible:ring-2 has-focus-visible:ring-indigo-300"
                  >
                    <input
                      type="checkbox"
                      checked={on}
                      onChange={() => {
                        changed();
                        setChosen((was) => {
                          const next = new Set(was);
                          if (on) next.delete(topic);
                          else next.add(topic);
                          return next;
                        });
                      }}
                      className="sr-only"
                    />
                    <span
                      aria-hidden
                      className={clsx(
                        "grid size-3.5 shrink-0 place-items-center rounded",
                        on
                          ? "bg-indigo-500 text-white"
                          : "shadow-[inset_0_0_0_1px_rgba(0,0,0,0.15)]",
                      )}
                    >
                      {on && (
                        <CheckIcon className="size-3 [&_path]:opacity-100" />
                      )}
                    </span>
                    <span
                      className={clsx(
                        "min-w-0 truncate",
                        on ? "text-zinc-900" : "text-zinc-500",
                      )}
                    >
                      {topic}
                    </span>
                  </label>
                </li>
              );
            })}
          </ul>
        )}
      </fieldset>

      {!desktop && (
        <input
          data-testid="export-path"
          aria-label="File to write"
          value={path}
          disabled={writing}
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

      <Progress job={job} />

      <div className="mt-3 flex items-center justify-end gap-2">
        {problem === null && failedOnExisting(job) && !desktop && (
          <button
            type="button"
            data-testid="export-replace"
            className={QUIET}
            onClick={() => start(path.trim(), true)}
          >
            Replace it
          </button>
        )}
        {writing && (
          <button
            type="button"
            data-testid="export-cancel"
            className={QUIET}
            onClick={() => {
              link.cancelExport().then(setJob).catch(fail);
            }}
          >
            Cancel
          </button>
        )}
        <button
          type="submit"
          data-testid="export-start"
          disabled={writing || none || !range}
          className={PRIMARY}
        >
          <MorphLabel>{writing ? "Exporting" : "Export"}</MorphLabel>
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

/** One of the two ways of choosing topics, as a pill pressed in when chosen. */
function TopicsChoice({
  on,
  testId,
  onClick,
  children,
}: {
  on: boolean;
  testId: string;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      aria-pressed={on}
      data-testid={testId}
      onClick={onClick}
      className={clsx(
        PILL_BUTTON,
        "gap-1 px-2.5",
        on
          ? "bg-zinc-100 text-zinc-900"
          : "text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900",
      )}
    >
      {children}
    </button>
  );
}

/** How far the export has got, or how it ended. */
function Progress({ job }: { job: ExportState }) {
  if (job.state === "idle") return null;
  if (job.state === "writing") {
    const [size, unit] = sizeText(job.bytes);
    return (
      <div data-testid="export-progress" data-state="writing" className="mt-3">
        <div className="h-1 overflow-hidden rounded-full bg-zinc-100">
          <div
            className="h-full rounded-full bg-indigo-500"
            style={{ width: `${percentText(job.done, false)}%` }}
          />
        </div>
        <p className="mt-1.5 flex gap-1 text-xs text-zinc-500">
          Writing
          <span
            className={`inline-block w-[3ch] text-right text-zinc-900 ${NUMBER}`}
          >
            {percentText(job.done, false)}
          </span>
          %
          <span className="ml-auto">
            <span className={`text-zinc-900 ${NUMBER}`}>
              {countText(job.messages)}
            </span>{" "}
            messages, <span className={`text-zinc-900 ${NUMBER}`}>{size}</span>{" "}
            {unit}
          </span>
        </p>
      </div>
    );
  }
  if (job.state === "done") {
    const [size, unit] = sizeText(job.fileBytes);
    const [took, tookUnit] = tookText(job.tookMs);
    return (
      <div
        data-testid="export-progress"
        data-state="done"
        data-path={job.path}
        data-messages={job.messages}
        className="mt-3 text-xs text-zinc-500"
      >
        <p className="text-pretty">
          Wrote{" "}
          <span className={`text-zinc-900 ${NUMBER}`}>
            {countText(job.messages)}
          </span>{" "}
          messages of{" "}
          <span className={`text-zinc-900 ${NUMBER}`}>
            {countText(job.topics)}
          </span>{" "}
          {job.topics === 1 ? "topic" : "topics"},{" "}
          <span className={`text-zinc-900 ${NUMBER}`}>{size}</span> {unit}, in{" "}
          <span className={`text-zinc-900 ${NUMBER}`}>{took}</span> {tookUnit}
          {job.events > 0 && (
            <>
              , with{" "}
              <span className={`text-zinc-900 ${NUMBER}`}>
                {countText(job.events)}
              </span>{" "}
              {job.events === 1 ? "event" : "events"}
            </>
          )}
          .
        </p>
        {job.latched.length > 0 && (
          <p className="mt-1 text-pretty">
            <InlineCode>
              {`${job.latched.map((topic) => `\`${topic}\``).join(", ")} carried from before the range, so the 3D panel has ${job.latched.length === 1 ? "it" : "them"} from its start.`}
            </InlineCode>
          </p>
        )}
        <p
          className="mt-1 truncate text-zinc-900"
          title={job.path}
          data-testid="export-written"
        >
          {nameOf(job.path)}
        </p>
      </div>
    );
  }
  if (job.state === "cancelled")
    return (
      <p
        data-testid="export-progress"
        data-state="cancelled"
        className="mt-3 text-xs text-zinc-500"
      >
        Cancelled. Nothing was left at {nameOf(job.path)}.
      </p>
    );
  return (
    <p
      role="alert"
      data-testid="export-progress"
      data-state="failed"
      className="mt-3 text-xs text-pretty text-red-600"
    >
      {job.problem}
    </p>
  );
}
