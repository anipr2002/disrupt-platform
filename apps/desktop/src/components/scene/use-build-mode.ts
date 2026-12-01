"use client";

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { DataLink } from "@/lib/datalink/client";
import {
  type Build,
  builtSystem,
  changesOf,
  discarded,
  readBuild,
  unsavedCount,
  unsavedNames,
} from "@/lib/scene/build";
import type { FrameSystem } from "@/lib/scene/frame-system";
import { configProblem } from "@/lib/workbench/config";
import { sentence } from "@/lib/workbench/sentence";

/** What build mode last said: done, or trouble to act on. */
export type BuildSaid = { words: string; trouble: boolean } | null;

/** The text and its changes, for the diff shown before saving. */
export interface BuildReview {
  before: string;
  after: string;
}

/**
 * How long a frame saved is still drawn where it was saved to while viam-server has
 * not yet given the frame system again. A configuration it will not apply never
 * changes the frame system, so the scene then shows what it does have.
 */
const APPLY_WITHIN_MS = 15_000;

const words = (error: unknown) =>
  sentence(error instanceof Error ? error.message : String(error));

/**
 * The Scene's build mode: whether it is on, the configuration it read and what it
 * would change (see `lib/scene/build.ts`), and saving, discarding and reviewing those
 * changes through the data link. The frame system to draw is `system` with the
 * changes made, kept in `shownRef` too for the drawing loop, which reads it every
 * frame and places the scene again whenever `versionRef` moves.
 */
export function useBuildMode(
  link: DataLink,
  playback: boolean,
  system: FrameSystem | null,
) {
  const [on, setOn] = useState(false);
  const [build, setBuildState] = useState<Build | null>(null);
  const buildRef = useRef<Build | null>(null);
  const [said, setSaid] = useState<BuildSaid>(null);
  const [saving, setSaving] = useState(false);
  /** Someone else changed the configuration since it was read. */
  const [conflict, setConflict] = useState(false);
  /** What was just saved, drawn until viam-server gives the new frame system. */
  const [applying, setApplying] = useState<Build | null>(null);
  const [review, setReview] = useState<BuildReview | null>(null);

  const setBuild = useCallback((next: Build) => {
    buildRef.current = next;
    setBuildState(next);
  }, []);

  // A new frame system is what viam-server made of the saved file: nothing saved is
  // drawn on top of it any more.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new frame system is what ends it
  useEffect(() => {
    setApplying(null);
  }, [system]);
  useEffect(() => {
    if (!applying) return;
    const timer = setTimeout(() => setApplying(null), APPLY_WITHIN_MS);
    return () => clearTimeout(timer);
  }, [applying]);

  // A recording cannot be changed.
  useEffect(() => {
    if (playback) setOn(false);
  }, [playback]);

  /** The configuration read again, keeping what is not saved, to save onto. */
  const read = useCallback(
    async (keep: Build | null): Promise<Build | null> => {
      try {
        const { text } = await link.config();
        const fresh = readBuild(text);
        if ("problem" in fresh) {
          setSaid({ words: fresh.problem, trouble: true });
          return null;
        }
        return keep
          ? {
              ...fresh,
              edited: keep.edited,
              added: keep.added,
              removed: keep.removed,
            }
          : fresh;
      } catch (error) {
        setSaid({
          words: `Build mode cannot read this machine's configuration: ${words(error)}`,
          trouble: true,
        });
        return null;
      }
    },
    [link],
  );

  /**
   * Turns build mode on, reading the configuration unless changes are waiting; true
   * once it is on, false if it could not be.
   */
  const enter = useCallback(async (): Promise<boolean> => {
    if (playback) return false;
    setSaid(null);
    const now = buildRef.current;
    if (now && unsavedCount(now) > 0) {
      setOn(true);
      return true;
    }
    const fresh = await read(null);
    if (!fresh) return false;
    setBuild(fresh);
    setConflict(false);
    setOn(true);
    return true;
  }, [playback, read, setBuild]);

  const leave = useCallback(() => {
    setOn(false);
    setReview(null);
    setSaid(null);
  }, []);

  /**
   * Saves every change as one change of the configuration, checked as the Configure
   * page checks a file, and refused if the configuration changed since it was read.
   */
  const save = useCallback(async () => {
    const now = buildRef.current;
    if (!now || saving || unsavedCount(now) === 0) return;
    const changes = changesOf(now);
    setSaving(true);
    setSaid(null);
    try {
      const { after } = await link.changeConfig(changes, { base: now.base });
      const problem = configProblem(after);
      if (problem) {
        setSaid({ words: problem, trouble: true });
        return;
      }
      await link.changeConfig(changes, { base: now.base, save: true });
      const fresh = readBuild(after);
      if ("problem" in fresh) return;
      setApplying(now);
      setBuild(fresh);
      setReview(null);
      setConflict(false);
      setSaid({
        words: "Saved. viam-server applies it by itself.",
        trouble: false,
      });
    } catch (error) {
      const message = words(error);
      setConflict(/changed elsewhere/i.test(message));
      setSaid({ words: message, trouble: true });
    } finally {
      setSaving(false);
    }
  }, [link, saving, setBuild]);

  /** Drops every change not saved. */
  const discard = useCallback(() => {
    const now = buildRef.current;
    if (!now) return;
    setBuild(discarded(now));
    setReview(null);
    setSaid(null);
  }, [setBuild]);

  /** After a change made elsewhere: the new configuration, with these changes on it. */
  const rebase = useCallback(async () => {
    const fresh = await read(buildRef.current);
    if (!fresh) return;
    setBuild(fresh);
    setConflict(false);
    setSaid(null);
  }, [read, setBuild]);

  /** Shows, or puts away, the change to the file that saving would make. */
  const toggleReview = useCallback(async () => {
    if (review) {
      setReview(null);
      return;
    }
    const now = buildRef.current;
    if (!now || unsavedCount(now) === 0) return;
    try {
      const { before, after } = await link.changeConfig(changesOf(now), {
        base: now.base,
      });
      setReview({ before, after });
    } catch (error) {
      const message = words(error);
      setConflict(/changed elsewhere/i.test(message));
      setSaid({ words: message, trouble: true });
    }
  }, [link, review]);

  // A change made after the diff was drawn makes it out of date.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new build is what makes it stale
  useEffect(() => {
    setReview(null);
  }, [build?.edited, build?.added, build?.removed]);

  const shown = applying ?? build;
  const displayed = useMemo(
    () => (system && shown ? builtSystem(system, shown) : system),
    [system, shown],
  );
  const unsaved = useMemo(
    () => (build ? unsavedNames(build) : new Set<string>()),
    [build],
  );

  return {
    on,
    build,
    buildRef,
    setBuild,
    displayed,
    unsaved,
    count: build ? unsavedCount(build) : 0,
    said,
    saving,
    conflict,
    review,
    enter,
    leave,
    save,
    discard,
    rebase,
    toggleReview,
  };
}

export type BuildMode = ReturnType<typeof useBuildMode>;
