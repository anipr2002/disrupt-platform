"use client";

import { useEffect, useState } from "react";
import type {
  Found,
  RecordedSignal,
  RecordingFile,
  Wanted,
} from "@/lib/datalink/client";
import { episodeDetail } from "@/lib/workbench/episodes";
import {
  extremeWord,
  type FindState,
  foundSummary,
  type PlayFrom,
  parseValue,
  unreadText,
} from "@/lib/workbench/find";
import { canPlay, recordingTitle } from "@/lib/workbench/recordings";
import { formatNumber } from "../trace-panel/readout";
import { FOCUS, NUMBER } from "../ui/styles";
import { FIELD, SECONDARY } from "./connect-form";
import { PartTitle } from "./page";

interface Props {
  /** The recordings listed on the page, to name those found and play them back. */
  files: RecordingFile[];
  /** What the row holds. Kept by the workbench, so it is still here on coming back. */
  state: FindState;
  onState: (state: FindState) => void;
  signals: () => Promise<RecordedSignal[]>;
  find: (wanted: Wanted) => Promise<Found>;
  /** Plays a recording back from one of the stretches found. */
  onPlay: (file: RecordingFile, from: PlayFrom) => void;
}

/**
 * Finds where a signal went above or below a value, in every finished recording:
 * pick the signal, the side and the value, and each stretch found is listed under
 * its recording, to play back from. Shows nothing until some recording is finished.
 */
export function FindRecordings({
  files,
  state,
  onState,
  signals: readSignals,
  find,
  onPlay,
}: Props) {
  const [signals, setSignals] = useState<RecordedSignal[]>([]);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  // What the recordings hold changes only when the list of them does.
  const listed = files.map((file) => file.file).join("\n");
  // biome-ignore lint/correctness/useExhaustiveDependencies: the list of recordings changing is what makes the signals stale
  useEffect(() => {
    let current = true;
    readSignals()
      .then((read) => {
        if (current) setSignals(read);
      })
      .catch(() => {
        if (current) setSignals([]);
      });
    return () => {
      current = false;
    };
  }, [readSignals, listed]);

  if (signals.length === 0) return null;

  const picked =
    signals.find((signal) => signal.name === state.signal) ?? signals[0];
  const result = state.result;

  const run = async () => {
    const value = parseValue(state.value);
    if (value === null) {
      setProblem("Type a number to compare with.");
      return;
    }
    const wanted: Wanted = { signal: picked.name, side: state.side, value };
    setProblem(null);
    setBusy(true);
    try {
      const found = await find(wanted);
      onState({ ...state, result: { wanted, unit: picked.unit, found } });
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="mt-8" data-testid="find-recordings">
      <PartTitle>Find</PartTitle>
      <form
        className="mt-2 flex items-center gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          void run();
        }}
      >
        <select
          aria-label="Signal to look in"
          value={picked.name}
          onChange={(event) =>
            onState({ ...state, signal: event.target.value })
          }
          className={`${FIELD} pr-1`}
        >
          {signals.map((signal) => (
            <option key={signal.name} value={signal.name}>
              {signal.name}
            </option>
          ))}
        </select>
        <div className="flex w-24 shrink-0">
          <select
            aria-label="Side of the value"
            value={state.side}
            onChange={(event) =>
              onState({
                ...state,
                side: event.target.value === "below" ? "below" : "above",
              })
            }
            className={`${FIELD} pr-1`}
          >
            <option value="above">above</option>
            <option value="below">below</option>
          </select>
        </div>
        <div className="flex w-24 shrink-0">
          <input
            aria-label="Value"
            inputMode="decimal"
            autoComplete="off"
            spellCheck={false}
            placeholder="0"
            value={state.value}
            onChange={(event) =>
              onState({ ...state, value: event.target.value })
            }
            className={`${FIELD} ${NUMBER}`}
          />
        </div>
        {picked.unit && (
          <span className="shrink-0 text-zinc-500">{picked.unit}</span>
        )}
        <button type="submit" disabled={busy} className={SECONDARY}>
          Find
        </button>
      </form>

      {problem && (
        <p role="alert" className="mt-2 text-xs text-red-600">
          {problem}
        </p>
      )}

      {result && (
        <>
          <p data-testid="find-summary" className="mt-3 text-zinc-500">
            <span className="text-zinc-900">{result.wanted.signal}</span>{" "}
            {foundSummary(result.wanted, result.unit, result.found)}
            {unreadText(result.found) && ` ${unreadText(result.found)}`}
          </p>
          {result.found.recordings.length > 0 && (
            <ul aria-label="Found" className="-mx-2 mt-1">
              {result.found.recordings.map((recording) => {
                const file = files.find((f) => f.file === recording.file);
                const title = file ? recordingTitle(file) : recording.file;
                const playable = file !== undefined && canPlay(file);
                return (
                  <li key={recording.file} data-testid="found-recording">
                    <p className="truncate px-2 pt-2 text-xs text-zinc-500">
                      {title}
                    </p>
                    <ul aria-label={`Found in ${title}`}>
                      {recording.stretches.map((stretch) => {
                        const detail = episodeDetail(stretch);
                        return (
                          <li key={stretch.t0Ns.toString()}>
                            <button
                              type="button"
                              disabled={!playable}
                              aria-label={`Play back ${title} from ${detail}`}
                              onClick={() =>
                                file &&
                                onPlay(file, {
                                  t0Ns: stretch.t0Ns,
                                  t1Ns: stretch.t1Ns,
                                  signal: result.wanted.signal,
                                })
                              }
                              className={`flex w-full items-baseline gap-3 rounded-lg px-2 py-1 text-left hover:bg-zinc-50 focus-visible:bg-zinc-50 disabled:hover:bg-transparent ${FOCUS}`}
                            >
                              <span className="min-w-0 flex-1 truncate tabular-nums">
                                {detail}
                              </span>
                              <span className="shrink-0 text-xs text-zinc-500">
                                {extremeWord(result.wanted.side)}{" "}
                                <span className={`${NUMBER} text-zinc-900`}>
                                  {formatNumber(stretch.extreme)}
                                </span>
                                {recording.unit && ` ${recording.unit}`}
                              </span>
                            </button>
                          </li>
                        );
                      })}
                      {recording.more > 0 && (
                        <li className="px-2 py-1 text-xs text-zinc-400">
                          and {recording.more} more
                        </li>
                      )}
                    </ul>
                  </li>
                );
              })}
            </ul>
          )}
        </>
      )}
    </section>
  );
}
