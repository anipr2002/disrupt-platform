"use client";

import { useCallback, useEffect, useState } from "react";
import type {
  Alert,
  Found,
  RecordedSignal,
  RecordingFile,
  Wanted,
} from "@/lib/datalink/client";
import { episodeDetail } from "@/lib/workbench/episodes";
import {
  alertsKey,
  alertText,
  extremeWord,
  type FindSignal,
  type FindState,
  findSignals,
  foundSummary,
  type PlayFrom,
  parseValue,
  trippedText,
  unreadText,
} from "@/lib/workbench/find";
import { canPlay, recordingTitle } from "@/lib/workbench/recordings";
import { errorSentence } from "@/lib/workbench/sentence";
import { TrashIcon } from "../icons/bulk/trash";
import { formatNumber } from "../trace-panel/readout";
import {
  Combobox,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxList,
} from "../ui/combobox";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "../ui/select";
import { FOCUS, ICON_BUTTON, NUMBER } from "../ui/styles";
import { FIELD, SECONDARY } from "./connect-form";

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
  /** The machine connected and its signals, or null with none. */
  machine: { address: string; signals: readonly FindSignal[] } | null;
  alerts: () => Promise<Alert[]>;
  setAlert: (wanted: Wanted) => Promise<Alert | null>;
  deleteAlert: (alert: number) => Promise<void>;
}

/** How often the alerts are asked about, to say which are past their value. */
const ALERTS_EVERY_MS = 1000;

/**
 * Finds where a signal went above or below a value, in every finished recording:
 * pick the signal, the side and the value, and each stretch found is listed under
 * its recording, to play back from. With a machine connected, the same three can be
 * watched from now on instead: an episode is marked each time the signal goes past
 * the value, and what is watched is listed with whether it is past it now. Shows
 * nothing until a recording is finished or a machine is connected.
 */
export function FindRecordings({
  files,
  state,
  onState,
  signals: readSignals,
  find,
  onPlay,
  machine,
  alerts: readAlerts,
  setAlert,
  deleteAlert,
}: Props) {
  const [recorded, setSignals] = useState<RecordedSignal[]>([]);
  const [watching, setWatching] = useState<Alert[]>([]);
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

  // Asked about while a machine is connected, since only then can one trip. Kept
  // out of the render unless something the screen shows has changed.
  const address = machine?.address ?? null;
  const refreshAlerts = useCallback(async () => {
    try {
      const read = await readAlerts();
      setWatching((current) =>
        alertsKey(current) === alertsKey(read) ? current : read,
      );
    } catch {
      // Asked again in a second.
    }
  }, [readAlerts]);
  useEffect(() => {
    if (address === null) {
      setWatching([]);
      return;
    }
    void refreshAlerts();
    const timer = setInterval(() => void refreshAlerts(), ALERTS_EVERY_MS);
    return () => clearInterval(timer);
  }, [address, refreshAlerts]);

  const signals = findSignals(recorded, machine?.signals ?? []);
  if (signals.length === 0) return null;

  const picked =
    signals.find((signal) => signal.name === state.signal) ?? signals[0];
  const result = state.result;
  const unitOf = (name: string) =>
    signals.find((signal) => signal.name === name)?.unit ?? "";
  // Only a signal the machine connected has can be watched.
  const watchable =
    machine?.signals.some((signal) => signal.name === picked.name) ?? false;

  const watch = async () => {
    const value = parseValue(state.value);
    if (value === null) {
      setProblem("Type a number to compare with.");
      return;
    }
    setProblem(null);
    try {
      await setAlert({ signal: picked.name, side: state.side, value });
    } catch (error) {
      setProblem(errorSentence(error));
    }
    await refreshAlerts();
  };
  const stopWatching = async (alert: number) => {
    setProblem(null);
    try {
      await deleteAlert(alert);
    } catch (error) {
      setProblem(errorSentence(error));
    }
    await refreshAlerts();
  };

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
      setProblem(errorSentence(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section
      className="mt-8 rounded-2xl bg-zinc-50 px-4 py-3"
      data-testid="find-recordings"
      aria-labelledby="find-recordings-title"
    >
      <h2 id="find-recordings-title" className="font-medium text-zinc-900">
        Find
      </h2>
      <p className="text-xs text-zinc-500">
        Where a signal went above or below a value, in every recording here.
      </p>
      <form
        className="mt-3 flex items-center gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          void run();
        }}
      >
        <Combobox
          items={signals}
          value={picked}
          onValueChange={(signal) => {
            if (signal) onState({ ...state, signal: signal.name });
          }}
          itemToStringLabel={(signal: (typeof signals)[number]) => signal.name}
          isItemEqualToValue={(a, b) => a.name === b.name}
        >
          <ComboboxInput aria-label="Signal to look in" className="flex-1" />
          <ComboboxContent>
            <ComboboxEmpty>No signal matches.</ComboboxEmpty>
            <ComboboxList>
              {(signal: (typeof signals)[number]) => (
                <ComboboxItem key={signal.name} value={signal}>
                  {signal.name}
                </ComboboxItem>
              )}
            </ComboboxList>
          </ComboboxContent>
        </Combobox>
        <div className="flex w-24 shrink-0">
          <Select
            value={state.side}
            onValueChange={(side) => {
              if (side) onState({ ...state, side });
            }}
          >
            <SelectTrigger aria-label="Side of the value">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="above">above</SelectItem>
              <SelectItem value="below">below</SelectItem>
            </SelectContent>
          </Select>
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
        {watchable && (
          <button
            type="button"
            title={`Marks an episode each time ${picked.name} goes ${state.side} the value on ${address}`}
            onClick={() => void watch()}
            className={SECONDARY}
          >
            Watch
          </button>
        )}
      </form>

      {problem && (
        <p role="alert" className="mt-2 text-xs text-red-600">
          {problem}
        </p>
      )}

      {watching.length > 0 && (
        <>
          <p className="mt-3 text-xs text-zinc-500">Watching {address}</p>
          <ul aria-label="Watching" className="-mx-2">
            {watching.map((alert) => {
              const text = alertText(alert, unitOf(alert.signal));
              const tripped = trippedText(alert);
              return (
                <li
                  key={alert.alert}
                  data-testid="alert"
                  data-tripped={tripped !== null}
                  className="flex items-center gap-3 px-2 py-0.5"
                >
                  <span className="min-w-0 flex-1 truncate">{text}</span>
                  <span
                    className={
                      tripped
                        ? "shrink-0 text-xs tabular-nums text-indigo-600"
                        : "shrink-0 text-xs text-zinc-500"
                    }
                  >
                    {tripped ?? "Marks an episode each time"}
                  </span>
                  <button
                    type="button"
                    aria-label={`Stop watching ${text}`}
                    title="Stop watching. Episodes already marked stay."
                    onClick={() => void stopWatching(alert.alert)}
                    className={ICON_BUTTON}
                  >
                    <TrashIcon className="size-4" />
                  </button>
                </li>
              );
            })}
          </ul>
        </>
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
