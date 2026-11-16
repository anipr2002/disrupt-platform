"use client";

import { Popover } from "@base-ui/react/popover";
import { clsx } from "clsx";
import {
  type Ref,
  useCallback,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
} from "react";
import type { RecordingFile, RecordingStatus } from "@/lib/datalink/client";
import {
  canPlay,
  defaultRecordingName,
  elapsedText,
  recordingDetail,
  recordingTitle,
} from "@/lib/workbench/recordings";
import type { RecordingControls } from "@/lib/workbench/use-recordings";
import { RecordIcon } from "../icons/bulk.generated";
import {
  FLOATING,
  FOCUS,
  ICON_BUTTON,
  NUMBER,
  PILL_BUTTON,
  PRESS,
} from "../ui/styles";

const FIELD =
  "h-8 min-w-0 flex-1 rounded-lg bg-zinc-100 px-2.5 text-[13px] text-zinc-900 outline-none placeholder:text-zinc-400 focus-visible:ring-2 focus-visible:ring-indigo-300";

const PRIMARY = `h-8 shrink-0 rounded-full bg-zinc-900 px-3.5 font-medium text-white hover:bg-zinc-700 ${PRESS} ${FOCUS}`;

const SECONDARY = `h-8 shrink-0 rounded-full bg-zinc-100 px-3.5 text-zinc-700 hover:bg-zinc-200 ${PRESS} ${FOCUS}`;

interface Props {
  status: RecordingStatus;
  controls: RecordingControls;
  /** Opens a recording to play back in place of the live view. */
  onPlay: (file: RecordingFile) => void;
  /** For opening the popover from elsewhere, such as the command palette. */
  ref?: Ref<{ open: () => void }>;
}

/**
 * Recordings, summoned from beside the machine's name: start and end a recording of
 * your own, keep one made on its own, and pick one to play back. While a recording of
 * your own is going, the button says so and counts how long.
 */
export function RecordingsMenu({ status, controls, onPlay, ref }: Props) {
  const [open, setOpen] = useState(false);
  const [files, setFiles] = useState<RecordingFile[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [placeholder, setPlaceholder] = useState("");
  const named = status.named;

  const refresh = useCallback(async () => {
    try {
      setFiles(await controls.list());
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    }
  }, [controls]);

  const changeOpen = (next: boolean) => {
    if (next) {
      setProblem(null);
      setPlaceholder(defaultRecordingName(Date.now()));
      void refresh();
    }
    setOpen(next);
  };
  useImperativeHandle(ref, () => ({ open: () => changeOpen(true) }));

  const act = async (work: () => Promise<unknown>) => {
    setProblem(null);
    try {
      await work();
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    }
    await refresh();
  };

  return (
    <Popover.Root open={open} onOpenChange={changeOpen}>
      {named ? (
        <Popover.Trigger
          data-testid="recordings"
          data-recording="named"
          aria-label={`Recordings: recording ${named.name}`}
          className={clsx(
            PILL_BUTTON,
            "gap-1.5 bg-indigo-50 pr-3 pl-2.5 text-indigo-600",
          )}
        >
          <span aria-hidden className="size-1.5 rounded-full bg-indigo-500" />
          Recording
          <Clock startedNs={named.startedNs} />
        </Popover.Trigger>
      ) : (
        <Popover.Trigger
          data-testid="recordings"
          data-recording={status.auto ? "auto" : "none"}
          aria-label="Recordings"
          title="Recordings"
          className={clsx(ICON_BUTTON, "data-popup-open:bg-zinc-100")}
        >
          <RecordIcon className="size-4" />
        </Popover.Trigger>
      )}
      <Popover.Portal>
        <Popover.Positioner side="bottom" align="start" sideOffset={6}>
          <Popover.Popup
            aria-label="Recordings"
            className={`w-96 origin-(--transform-origin) rounded-[20px] bg-white p-3 text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 motion-reduce:transition-none ${FLOATING}`}
          >
            <Popover.Title className="font-semibold tracking-tighter">
              Recordings
            </Popover.Title>
            <Popover.Description className="mt-0.5 text-pretty text-zinc-500">
              {status.auto
                ? `Everything from ${status.auto.machine} is being recorded. The oldest are deleted to make room unless you keep them.`
                : "A machine is recorded on its own while it is connected."}
            </Popover.Description>

            {status.auto &&
              (named ? (
                <div className="mt-3 flex items-center gap-2">
                  <p className="min-w-0 flex-1 truncate">
                    <span className="text-zinc-500">Recording </span>
                    <span className="font-medium">{named.name}</span>
                  </p>
                  <button
                    type="button"
                    onClick={() => void act(controls.end)}
                    className={SECONDARY}
                  >
                    End recording
                  </button>
                </div>
              ) : (
                <form
                  className="mt-3 flex gap-2"
                  onSubmit={(event) => {
                    event.preventDefault();
                    const given = name.trim() || placeholder;
                    void act(async () => {
                      await controls.record(given);
                      setName("");
                    });
                  }}
                >
                  <input
                    aria-label="Name of the recording"
                    placeholder={placeholder}
                    autoComplete="off"
                    spellCheck={false}
                    value={name}
                    onChange={(event) => setName(event.target.value)}
                    className={FIELD}
                  />
                  <button type="submit" className={PRIMARY}>
                    Record
                  </button>
                </form>
              ))}

            {(problem ?? status.problem) && (
              <p role="alert" className="mt-2 text-xs text-red-600">
                {problem ?? status.problem}
              </p>
            )}

            <section className="mt-3">
              <h3 className="px-1 text-xs text-zinc-400">Recent</h3>
              {files === null ? (
                <p className="mt-1 px-1 text-zinc-400">Reading…</p>
              ) : files.length === 0 ? (
                <p className="mt-1 px-1 text-zinc-400">No recordings yet.</p>
              ) : (
                <ul
                  aria-label="Recordings"
                  className="-mx-1 mt-1 max-h-72 overflow-y-auto"
                >
                  {files.map((file) => (
                    <RecordingRow
                      key={file.file}
                      file={file}
                      onPlay={() => {
                        setOpen(false);
                        onPlay(file);
                      }}
                      onKeep={() => void act(() => controls.keep(file.file))}
                    />
                  ))}
                </ul>
              )}
            </section>

            {status.folder && (
              <p
                data-testid="recordings-folder"
                className="mt-3 truncate px-1 text-xs text-zinc-400"
                title={status.folder}
              >
                In {status.folder}
              </p>
            )}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

function RecordingRow({
  file,
  onPlay,
  onKeep,
}: {
  file: RecordingFile;
  onPlay: () => void;
  onKeep: () => void;
}) {
  const title = recordingTitle(file);
  const playable = canPlay(file);
  return (
    <li data-testid="recording" className="flex items-center gap-1">
      <button
        type="button"
        disabled={!playable}
        aria-label={playable ? `Play back ${title}` : title}
        title={file.problem ?? undefined}
        onClick={onPlay}
        className={`grid min-w-0 flex-1 gap-0.5 rounded-lg px-2 py-1.5 text-left hover:bg-zinc-100 focus-visible:bg-zinc-100 disabled:hover:bg-transparent ${FOCUS}`}
      >
        <span
          className={clsx("truncate font-medium", !playable && "text-zinc-500")}
        >
          {title}
        </span>
        <span className="truncate text-xs text-zinc-500">
          {file.problem ?? recordingDetail(file)}
        </span>
      </button>
      {!file.kept && (
        <button
          type="button"
          onClick={onKeep}
          aria-label={`Keep ${title}`}
          className={`h-7 shrink-0 rounded-full px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${PRESS} ${FOCUS}`}
        >
          Keep
        </button>
      )}
    </li>
  );
}

/**
 * How long a recording has run, written in place once a second rather than through
 * React, and padded so it never moves the words beside it.
 */
function Clock({ startedNs }: { startedNs: bigint }) {
  const ref = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const write = () => {
      if (ref.current) {
        ref.current.textContent = elapsedText(startedNs, Date.now());
      }
    };
    write();
    const timer = setInterval(write, 1000);
    return () => clearInterval(timer);
  }, [startedNs]);
  return <span ref={ref} data-testid="recording-clock" className={NUMBER} />;
}
