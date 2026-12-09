"use client";

import { clsx } from "clsx";
import dynamic from "next/dynamic";
import { type CSSProperties, useEffect, useRef, useState } from "react";
import { SlidingThumb } from "@/components/ui/sliding-thumb";
import {
  SDK_LANGUAGES,
  SDK_WORDS,
  type SdkLanguage,
  type SdkTarget,
  sdkCode,
} from "@/lib/workbench/sdk-code";
import { CheckIcon } from "../icons/bulk/check";
import { CopyIcon } from "../icons/bulk/copy";
import { HAIRLINE, ICON_BUTTON } from "../ui/styles";
import { CopyLine } from "./copy-line";

/**
 * The code, coloured by Shiki through `@pierre/diffs`, which is fetched the first time
 * Connect shows it, as for Configure's history.
 */
const File = dynamic(
  () => import("@pierre/diffs/react").then((diffs) => diffs.File),
  {
    ssr: false,
    loading: () => <p className="px-3 py-2 text-zinc-500">Reading…</p>,
  },
);

const CODE_OPTIONS = {
  disableFileHeader: true,
  overflow: "scroll",
  themeType: "light",
  preferredHighlighter: "shiki-js",
} as const;

const CODE_STYLE = {
  "--diffs-font-family": "var(--font-mono)",
  "--diffs-header-font-family": "var(--font-sans)",
  "--diffs-font-size": "12px",
  "--diffs-line-height": "20px",
} as CSSProperties;

/**
 * A program that reaches this machine with Viam's own SDK, in the language picked:
 * how to get the SDK, the code with a button to copy it, and the version it was tried
 * with. A machine that takes a key gets the key's ID; the key comes from VIAM_API_KEY.
 */
export function SdkCodeView({ target }: { target: SdkTarget }) {
  const [language, setLanguage] = useState<SdkLanguage>("python");
  const code = sdkCode(language, target);
  const words = SDK_WORDS[language];

  return (
    <div className="mt-2">
      <fieldset className="relative isolate flex w-fit rounded-full bg-zinc-100 p-0.5">
        <legend className="sr-only">Language</legend>
        <SlidingThumb on={language} />
        {SDK_LANGUAGES.map((choice) => (
          <label
            key={choice}
            className={clsx(
              "relative flex h-6 cursor-default items-center rounded-full px-2.5 text-xs has-focus-visible:ring-2 has-focus-visible:ring-indigo-300",
              choice === language
                ? "font-medium text-zinc-900"
                : "text-zinc-500 hover:text-zinc-900",
            )}
          >
            <input
              type="radio"
              name="sdk-language"
              value={choice}
              checked={choice === language}
              onChange={() => setLanguage(choice)}
              className="sr-only"
            />
            {SDK_WORDS[choice].name}
          </label>
        ))}
      </fieldset>

      <CopyLine
        line={words.install}
        label={`Copy how to get the ${words.name} SDK`}
      />

      <div
        data-testid="sdk-code"
        // The code as it is copied, for whatever reads it without the colours.
        data-code={code}
        data-language={language}
        className={`relative mt-2 overflow-hidden rounded-xl bg-white py-2 ${HAIRLINE}`}
        style={CODE_STYLE}
      >
        <File
          file={{ name: words.file, contents: code }}
          options={CODE_OPTIONS}
          disableWorkerPool
        />
        <CopyCode code={code} label={`Copy the ${words.name} code`} />
      </div>
      <p className="mt-1.5 text-pretty text-xs text-zinc-500">
        Tried with {words.tried}.
        {target.keyId !== null &&
          " Set VIAM_API_KEY to the key before running it; it is never shown here."}
      </p>
    </div>
  );
}

function CopyCode({ code, label }: { code: string; label: string }) {
  const [copied, setCopied] = useState(false);
  const clear = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(clear.current), []);
  return (
    // Placed by a wrapper: the button's own look positions it for its press area.
    <div className="absolute top-1.5 right-1.5">
      <button
        type="button"
        aria-label={label}
        title="Copy"
        onClick={() => {
          void navigator.clipboard.writeText(code).then(() => {
            setCopied(true);
            clearTimeout(clear.current);
            clear.current = setTimeout(() => setCopied(false), 1_500);
          });
        }}
        className={`bg-white ${ICON_BUTTON}`}
      >
        {copied ? (
          <CheckIcon className="size-3.5 text-zinc-700" />
        ) : (
          <CopyIcon className="size-3.5" />
        )}
      </button>
    </div>
  );
}
