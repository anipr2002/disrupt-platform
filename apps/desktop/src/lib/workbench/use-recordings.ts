"use client";

import { useCallback, useEffect, useState } from "react";
import {
  type Alert,
  type Catalog,
  DataLink,
  type Episode,
  type Found,
  type RecordedSignal,
  type RecordingFile,
  type RecordingStatus,
  type Wanted,
} from "@/lib/datalink/client";
import { resolveEndpoint } from "@/lib/datalink/endpoint";

/** How often what is being recorded is asked about. */
const EVERY_MS = 1000;

/** What changes in a status that the screen shows; equal keys need no new render. */
export function recordingKey(status: RecordingStatus): string {
  return JSON.stringify([
    status.folder,
    status.auto?.file ?? null,
    status.named?.file ?? null,
    status.problem,
    status.episode?.episode ?? null,
  ]);
}

export interface RecordingControls {
  /** Null until the engine has answered once. */
  status: RecordingStatus | null;
  /** Every recording, newest first, read from disk when asked. */
  list: () => Promise<RecordingFile[]>;
  /** Starts a recording by hand. */
  record: (name: string) => Promise<void>;
  /** Ends the recording started by hand. */
  end: () => Promise<void>;
  /** Keeps a recording made on its own; resolves with its new file. */
  keep: (file: string) => Promise<string>;
  /** Where a signal was above or below a value, in every finished recording. */
  find: (wanted: Wanted) => Promise<Found>;
  /** The signals the finished recordings hold, by name. */
  recordedSignals: () => Promise<RecordedSignal[]>;
  /** The alerts set on the machine connected. */
  alerts: () => Promise<Alert[]>;
  /** Watches a signal of the machine connected for going past a value. */
  setAlert: (wanted: Wanted) => Promise<Alert | null>;
  /** Stops watching. */
  deleteAlert: (alert: number) => Promise<void>;
  /** Begins an episode now, on the machine connected. */
  beginEpisode: () => Promise<void>;
  /** Ends the episode begun; resolves with it, or null with no engine to ask. */
  endEpisode: () => Promise<Episode | null>;
}

/** What is being recorded, kept up to date while `link` is open. */
export function useRecordings(
  link: DataLink | null,
  onError: (message: string) => void,
): RecordingControls {
  const [status, setStatus] = useState<RecordingStatus | null>(null);

  const take = useCallback((next: RecordingStatus) => {
    setStatus((current) =>
      current && recordingKey(current) === recordingKey(next) ? current : next,
    );
  }, []);

  useEffect(() => {
    if (!link) return;
    let current = true;
    let asking = false;
    const poll = () => {
      if (asking) return;
      asking = true;
      link
        .recording()
        .then((next) => {
          if (current) take(next);
        })
        .catch((error: unknown) => {
          if (current)
            onError(error instanceof Error ? error.message : String(error));
        })
        .finally(() => {
          asking = false;
        });
    };
    poll();
    const timer = setInterval(poll, EVERY_MS);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [link, onError, take]);

  const list = useCallback(async () => (link ? link.recordings() : []), [link]);
  const find = useCallback(
    async (wanted: Wanted) =>
      link
        ? link.find(wanted)
        : { recordings: [], searched: 0, writing: 0, unread: 0 },
    [link],
  );
  const recordedSignals = useCallback(
    async () => (link ? link.recordedSignals() : []),
    [link],
  );
  const alerts = useCallback(async () => (link ? link.alerts() : []), [link]);
  const setAlert = useCallback(
    async (wanted: Wanted) => (link ? link.setAlert(wanted) : null),
    [link],
  );
  const deleteAlert = useCallback(
    async (alert: number) => {
      if (link) await link.deleteAlert(alert);
    },
    [link],
  );
  const record = useCallback(
    async (name: string) => {
      if (link) take(await link.record(name));
    },
    [link, take],
  );
  const end = useCallback(async () => {
    if (link) take(await link.endRecording());
  }, [link, take]);
  const keep = useCallback(
    async (file: string) => {
      if (!link) return file;
      const kept = await link.keep(file);
      take(await link.recording());
      return kept;
    },
    [link, take],
  );

  const beginEpisode = useCallback(async () => {
    if (link) take(await link.beginEpisode());
  }, [link, take]);
  const endEpisode = useCallback(async () => {
    if (!link) return null;
    const ended = await link.endEpisode();
    take(await link.recording());
    return ended;
  }, [link, take]);

  return {
    status,
    list,
    find,
    recordedSignals,
    alerts,
    setAlert,
    deleteAlert,
    record,
    end,
    keep,
    beginEpisode,
    endEpisode,
  };
}

/** A recording being played back, as the workbench needs it. */
export type Playback =
  | { state: "opening"; file: RecordingFile }
  | {
      state: "open";
      file: RecordingFile;
      link: DataLink;
      catalog: Catalog;
      /** The cameras it has pictures of, by name. */
      cameras: string[];
    }
  | { state: "failed"; file: RecordingFile; problem: string };

/**
 * Opens `file` to play back on a link of its own while it is set, and closes that
 * link when it is cleared or another is chosen. The live link is left as it is.
 */
export function usePlayback(file: RecordingFile | null): Playback | null {
  const [playback, setPlayback] = useState<Playback | null>(null);

  useEffect(() => {
    if (!file) {
      setPlayback(null);
      return;
    }
    setPlayback({ state: "opening", file });
    const given = new AbortController();
    let opened: DataLink | null = null;
    const open = async () => {
      const link = await DataLink.connect(
        await resolveEndpoint(),
        given.signal,
        file.file,
      );
      opened = link;
      const [catalog, cameras] = await Promise.all([
        link.catalog(),
        link.cameras(),
      ]);
      if (!given.signal.aborted) {
        setPlayback({ state: "open", file, link, catalog, cameras });
      }
    };
    open().catch((error: unknown) => {
      if (given.signal.aborted) return;
      setPlayback({
        state: "failed",
        file,
        problem: error instanceof Error ? error.message : String(error),
      });
    });
    return () => {
      given.abort();
      opened?.close();
    };
  }, [file]);

  return playback;
}
