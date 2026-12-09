"use client";

import { clsx } from "clsx";
import { useCallback, useEffect, useState } from "react";
import type {
  Episode,
  RecordingFile,
  RecordingStatus,
} from "@/lib/datalink/client";
import {
  episodeCountWords,
  episodeDetail,
  OPERATOR,
} from "@/lib/workbench/episodes";
import type { FindSignal, FindState, PlayFrom } from "@/lib/workbench/find";
import {
  canPlay,
  defaultRecordingName,
  recordingDays,
  recordingDetail,
  recordingTimeTitle,
  recordingTitle,
} from "@/lib/workbench/recordings";
import type { RecordingControls } from "@/lib/workbench/use-recordings";
import { SourceMark } from "../ui/source-mark";
import { FOCUS, PRESS } from "../ui/styles";
import { FIELD, PRIMARY, SECONDARY } from "./connect-form";
import { FindRecordings } from "./find-recordings";
import { Page, PartTitle } from "./page";

interface Props {
  status: RecordingStatus;
  controls: RecordingControls;
  /**
   * Opens a recording to play back in place of the live view, at a stretch of it
   * when one is given: an episode, or one a search found.
   */
  onPlay: (file: RecordingFile, from?: PlayFrom) => void;
  /** What the find row holds, kept by the workbench while a recording is played. */
  find: FindState;
  onFind: (state: FindState) => void;
  /** The signals of the machine connected, which can be watched. */
  liveSignals: readonly FindSignal[];
}

/**
 * Every recording on this computer: start and end one of your own while a machine is
 * connected, keep one made on its own, and pick one to play back. While a recording of
 * your own is going, the sidebar says so and counts how long. A recording with
 * episodes marked in it says how many, and lists them when asked, each to play back
 * from. Once a recording is finished, the page also finds where a signal went above
 * or below a value in any of them.
 */
export function RecordingsPage({
  status,
  controls,
  onPlay,
  find,
  onFind,
  liveSignals,
}: Props) {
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
          ? `Everything from ${status.auto.machine} is being recorded. The oldest are deleted to make room, except those you keep or mark an episode in.`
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

      {files !== null && (
        <FindRecordings
          files={files}
          state={find}
          onState={onFind}
          signals={controls.recordedSignals}
          find={controls.find}
          onPlay={onPlay}
          machine={
            status.auto
              ? { address: status.auto.machine, signals: liveSignals }
              : null
          }
          alerts={controls.alerts}
          setAlert={controls.setAlert}
          deleteAlert={controls.deleteAlert}
        />
      )}

      {files === null ? (
        <p className="mt-8 text-zinc-400">Reading…</p>
      ) : files.length === 0 ? (
        <p className="mt-8 text-zinc-400">No recordings yet.</p>
      ) : (
        recordingDays(files, Date.now()).map((day) => (
          <section
            key={day.label}
            aria-label={day.label}
            data-testid="recording-day"
            className="mt-8"
          >
            <div className="flex items-baseline justify-between gap-3">
              <PartTitle>{day.label}</PartTitle>
              <span className="text-xs text-zinc-400 tabular-nums">
                {day.summary}
              </span>
            </div>
            <ul
              aria-label={`Recordings, ${day.label}`}
              className="-mx-2 mt-1 flex flex-col gap-px"
            >
              {day.files.map((file) => (
                <RecordingRow
                  key={file.file}
                  file={file}
                  onPlay={(episode) =>
                    onPlay(
                      file,
                      episode && {
                        t0Ns: episode.t0Ns,
                        t1Ns: episode.t1Ns,
                        episode,
                      },
                    )
                  }
                  onKeep={() => void act(() => controls.keep(file.file))}
                />
              ))}
            </ul>
          </section>
        ))
      )}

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
  onPlay: (episode?: Episode) => void;
  onKeep: () => void;
}) {
  const title = recordingTitle(file);
  // Under its day, one made on its own is called by the time it began.
  const shortTitle = recordingTimeTitle(file);
  const playable = canPlay(file);
  const [listed, setListed] = useState(false);
  const pill = `h-7 shrink-0 rounded-full px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${PRESS} ${FOCUS}`;
  return (
    <li
      data-testid="recording"
      data-file={file.file}
      className="group/row rounded-xl has-[[data-play]:hover]:bg-zinc-50"
    >
      <div className="flex items-center gap-1 pr-1">
        <button
          type="button"
          data-play
          disabled={!playable}
          aria-label={playable ? `Play back ${title}` : title}
          title={file.problem ?? undefined}
          onClick={() => onPlay()}
          className={`flex min-w-0 flex-1 items-center gap-3 rounded-xl px-2 py-2 text-left focus-visible:bg-zinc-50 ${FOCUS}`}
        >
          <SourceMark kind="recording" />
          <span className="grid min-w-0 flex-1 gap-0.5">
            <span className="flex min-w-0 items-center gap-1.5">
              {file.writing && (
                <span
                  aria-hidden
                  className="size-1.5 shrink-0 rounded-full bg-indigo-500"
                />
              )}
              <span
                className={clsx(
                  "truncate font-medium",
                  !playable && "text-zinc-500",
                  shortTitle !== file.name && "tabular-nums",
                )}
              >
                {shortTitle}
              </span>
            </span>
            <span className="truncate text-xs text-zinc-500 tabular-nums">
              {file.problem ?? recordingDetail(file)}
            </span>
          </span>
        </button>
        {file.episodes.length > 0 && (
          <button
            type="button"
            aria-expanded={listed}
            aria-label={`${episodeCountWords(file.episodes.length)} in ${title}`}
            onClick={() => setListed((shown) => !shown)}
            className={clsx(pill, listed && "bg-zinc-100 text-zinc-900")}
          >
            {episodeCountWords(file.episodes.length)}
          </button>
        )}
        {file.kept ? (
          <span className="shrink-0 px-2.5 text-xs text-zinc-400">Kept</span>
        ) : (
          // Offered under the pointer or the keyboard, so the list reads as recordings.
          <button
            type="button"
            onClick={onKeep}
            aria-label={`Keep ${title}`}
            className={clsx(
              pill,
              "opacity-0 transition-opacity duration-150 group-focus-within/row:opacity-100 group-hover/row:opacity-100 motion-reduce:transition-none",
            )}
          >
            Keep
          </button>
        )}
      </div>
      {listed && (
        <ul aria-label={`Episodes in ${title}`} className="mb-2 pl-4">
          {file.episodes.map((episode) => (
            <li key={episode.episode}>
              <button
                type="button"
                disabled={!playable}
                aria-label={
                  playable ? `Play back ${episode.name}` : episode.name
                }
                title={playable ? undefined : "Being recorded now"}
                onClick={() => onPlay(episode)}
                className={`grid w-full rounded-lg px-2 py-1 text-left hover:bg-zinc-50 focus-visible:bg-zinc-50 disabled:hover:bg-transparent ${FOCUS}`}
              >
                <span className="flex items-baseline gap-3">
                  <span
                    className={clsx(
                      "min-w-0 flex-1 truncate",
                      !playable && "text-zinc-500",
                    )}
                  >
                    {episode.name}
                  </span>
                  <span className="shrink-0 text-xs tabular-nums text-zinc-500">
                    {episodeDetail(episode)}
                    {episode.by !== OPERATOR && ` · by ${episode.by}`}
                  </span>
                </span>
                {episode.note && (
                  <span
                    data-testid="episode-note"
                    className="truncate text-xs text-zinc-500"
                  >
                    {episode.note.split("\n")[0]}
                  </span>
                )}
              </button>
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}
