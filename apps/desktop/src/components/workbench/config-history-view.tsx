"use client";

import { clsx } from "clsx";
import dynamic from "next/dynamic";
import { type CSSProperties, useEffect, useRef, useState } from "react";
import type { ConfigVersionList, DataLink } from "@/lib/datalink/client";
import { SOURCE_WORDS, versionWhen } from "@/lib/workbench/config-history";
import { FOCUS, NUMBER } from "../ui/styles";
import { PRIMARY } from "./connect-form";

/**
 * The diff, with Shiki behind it, is fetched the first time a version is compared:
 * it is several times the size of everything else on the main screen.
 */
const MultiFileDiff = dynamic(
  () => import("@pierre/diffs/react").then((diffs) => diffs.MultiFileDiff),
  {
    ssr: false,
    loading: () => <p className="text-zinc-500">Reading…</p>,
  },
);

/**
 * How the diff is drawn: one column, as the panel is narrow; long lines wrapped;
 * unchanged runs folded, each saying how many lines it holds; no file header, since the
 * panel says which file. Shiki's JavaScript engine colours it, since the window's
 * security policy allows no WebAssembly.
 */
const DIFF_OPTIONS = {
  diffStyle: "unified",
  disableFileHeader: true,
  overflow: "wrap",
  hunkSeparators: "line-info",
  themeType: "light",
  preferredHighlighter: "shiki-js",
} as const;

/** The app's own faces and sizes, which the diff reads through these variables. */
const DIFF_STYLE = {
  "--diffs-font-family": "var(--font-mono)",
  "--diffs-header-font-family": "var(--font-sans)",
  "--diffs-font-size": "12px",
  "--diffs-line-height": "20px",
} as CSSProperties;

/**
 * The kept versions of the configuration, newest first. Picking one shows what putting
 * it back would change in the editor's text, and puts it there; saving it is then up to
 * the person, as with any edit.
 */
export function ConfigHistoryView({
  link,
  editing,
  onPutBack,
}: {
  link: DataLink;
  /** The text in the editor now, which a version is compared with. */
  editing: string;
  onPutBack: (text: string) => void;
}) {
  const [list, setList] = useState<ConfigVersionList | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [chosen, setChosen] = useState<bigint | null>(null);
  const [texts, setTexts] = useState<ReadonlyMap<bigint, string>>(new Map());
  // The newest is usually what the file holds now; once, move past it to one that
  // differs, which is what a person opening the history is looking for.
  const movedPast = useRef(false);

  useEffect(() => {
    let current = true;
    link
      .configVersions()
      .then((got) => {
        if (!current) return;
        setList(got);
        setChosen(got.versions[0]?.tNs ?? null);
      })
      .catch((error: unknown) => {
        if (current) setProblem(message(error));
      });
    return () => {
      current = false;
    };
  }, [link]);

  // The text of the version chosen, read once.
  useEffect(() => {
    if (chosen === null || texts.has(chosen)) return;
    let current = true;
    link
      .configVersion(chosen)
      .then((text) => {
        if (current) setTexts((before) => new Map(before).set(chosen, text));
      })
      .catch((error: unknown) => {
        if (current) setProblem(message(error));
      });
    return () => {
      current = false;
    };
  }, [link, chosen, texts]);

  const chosenText = chosen === null ? undefined : texts.get(chosen);
  useEffect(() => {
    if (movedPast.current || chosenText === undefined || !list) return;
    movedPast.current = true;
    if (chosenText === editing && list.versions.length > 1) {
      setChosen(list.versions[1].tNs);
    }
  }, [chosenText, editing, list]);

  if (problem) {
    return <p className="break-words text-red-600">{problem}</p>;
  }
  if (!list) return <p className="text-zinc-500">Reading…</p>;
  if (!list.kept) {
    return (
      <p className="text-zinc-500">
        This engine keeps no earlier versions of a configuration.
      </p>
    );
  }
  if (list.versions.length === 0) {
    return <p className="text-zinc-500">No versions kept yet.</p>;
  }

  const now = Date.now();
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <ul
        aria-label="Versions"
        // Five and a half rows: the cut row says there are more.
        className="-mx-1 flex max-h-[154px] shrink-0 flex-col overflow-y-auto"
      >
        {list.versions.map((version) => {
          const picked = version.tNs === chosen;
          return (
            <li key={version.tNs.toString()} className="shrink-0">
              <button
                type="button"
                aria-pressed={picked}
                onClick={() => setChosen(version.tNs)}
                className={clsx(
                  "flex h-7 w-full items-center gap-2 rounded-lg px-1 text-left",
                  FOCUS,
                  picked
                    ? "bg-indigo-50 text-indigo-700"
                    : "text-zinc-900 hover:bg-zinc-50",
                )}
              >
                <span className={`text-xs ${NUMBER}`}>
                  {versionWhen(version.tNs, now)}
                </span>
                <span
                  className={clsx(
                    "ml-auto",
                    picked ? "text-indigo-500" : "text-zinc-400",
                  )}
                >
                  {SOURCE_WORDS[version.source]}
                </span>
              </button>
            </li>
          );
        })}
      </ul>

      <section
        aria-label="What putting it back changes"
        className="flex min-h-0 flex-1 flex-col gap-1.5"
      >
        <h3 className="text-xs text-zinc-500">
          What putting it back changes in the editor
        </h3>
        {chosenText === undefined ? (
          <p className="text-zinc-500">Reading…</p>
        ) : chosenText === editing ? (
          <p data-testid="version-same" className="text-zinc-500">
            Nothing: it is the same as the editor's text.
          </p>
        ) : (
          <div
            data-testid="version-diff"
            className="min-h-0 flex-1 overflow-auto rounded-xl"
            style={DIFF_STYLE}
          >
            <MultiFileDiff
              // From the editor's text to the version: what putting it back does.
              oldFile={{ name: "config.json", contents: editing }}
              newFile={{ name: "config.json", contents: chosenText }}
              options={DIFF_OPTIONS}
              disableWorkerPool
            />
          </div>
        )}
      </section>

      <div>
        <button
          type="button"
          disabled={chosenText === undefined || chosenText === editing}
          onClick={() => chosenText !== undefined && onPutBack(chosenText)}
          className={`${PRIMARY} disabled:opacity-40`}
        >
          Put back in the editor
        </button>
      </div>
    </div>
  );
}

const message = (error: unknown) =>
  error instanceof Error ? error.message : String(error);
