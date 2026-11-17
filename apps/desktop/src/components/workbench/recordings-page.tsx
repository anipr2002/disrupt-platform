"use client";

import { clsx } from "clsx";
import { useCallback, useEffect, useState } from "react";
import type { RecordingFile, RecordingStatus } from "@/lib/datalink/client";
import {
  canPlay,
  defaultRecordingName,
  recordingDetail,
  recordingTitle,
} from "@/lib/workbench/recordings";
import type { RecordingControls } from "@/lib/workbench/use-recordings";
import { FOCUS, PRESS } from "../ui/styles";
import { FIELD, PRIMARY, SECONDARY } from "./connect-form";
import { Page, PartTitle } from "./page";

interface Props {
  status: RecordingStatus;
  controls: RecordingControls;
  /** Opens a recording to play back in place of the live view. */
  onPlay: (file: RecordingFile) => void;
}

/**
 * Every recording on this computer: start and end one of your own while a machine is
 * connected, keep one made on its own, and pick one to play back. While a recording of
 * your own is going, the sidebar says so and counts how long.
 */
export function RecordingsPage({ status, controls, onPlay }: Props) {
  const [files, setFiles] = useState<RecordingFile[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [placeholder, setPlaceholder] = useState("");
  const named = status.named;

  // The controls are a fresh object each time; the function in them is not.
  const list = controls.list;
  const refresh = useCallback(async () => {
    try {
      setFiles(await list());
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    }
  }, [list]);

  useEffect(() => {
    setPlaceholder(defaultRecordingName(Date.now()));
  }, []);
  // Read again when a recording starts or ends, wherever that was asked for.
  const recordingNow = `${status.auto?.machine ?? ""}|${named?.name ?? ""}`;
  // biome-ignore lint/correctness/useExhaustiveDependencies: what is being recorded changing is what makes the list stale
  useEffect(() => {
    void refresh();
  }, [refresh, recordingNow]);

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
    <Page
      title="Recordings"
      description={
        status.auto
          ? `Everything from ${status.auto.machine} is being recorded. The oldest are deleted to make room unless you keep them.`
          : "A machine is recorded on its own while it is connected."
      }
    >
      {status.auto &&
        (named ? (
          <div className="mt-6 flex items-center gap-2">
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
            className="mt-6 flex gap-2"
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

      <section className="mt-8">
        <PartTitle>Recent</PartTitle>
        {files === null ? (
          <p className="mt-2 text-zinc-400">Reading…</p>
        ) : files.length === 0 ? (
          <p className="mt-2 text-zinc-400">No recordings yet.</p>
        ) : (
          <ul aria-label="Recordings" className="-mx-2 mt-1">
            {files.map((file) => (
              <RecordingRow
                key={file.file}
                file={file}
                onPlay={() => onPlay(file)}
                onKeep={() => void act(() => controls.keep(file.file))}
              />
            ))}
          </ul>
        )}
      </section>

      {status.folder && (
        <p
          data-testid="recordings-folder"
          className="mt-4 truncate text-xs text-zinc-400"
          title={status.folder}
        >
          In {status.folder}
        </p>
      )}
    </Page>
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
        className={`grid min-w-0 flex-1 gap-0.5 rounded-lg px-2 py-1.5 text-left hover:bg-zinc-50 focus-visible:bg-zinc-50 disabled:hover:bg-transparent ${FOCUS}`}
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
