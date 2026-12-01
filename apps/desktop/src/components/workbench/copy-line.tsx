"use client";

import { useEffect, useRef, useState } from "react";
import { CheckIcon } from "../icons/bulk/check";
import { CopyIcon } from "../icons/bulk/copy";
import { ICON_BUTTON, NUMBER } from "../ui/styles";

/** A line to paste into a terminal, with a button that copies it. */
export function CopyLine({ line, label }: { line: string; label: string }) {
  const [copied, setCopied] = useState(false);
  const clear = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(clear.current), []);

  return (
    <div className="mt-1 flex items-start gap-1 rounded-lg bg-zinc-50 py-1 pr-1 pl-2.5">
      <code
        className={`min-w-0 flex-1 py-1 text-[11px] leading-4 break-all text-zinc-700 select-all ${NUMBER}`}
      >
        {line}
      </code>
      <button
        type="button"
        aria-label={label}
        title="Copy"
        onClick={() => {
          void navigator.clipboard.writeText(line).then(() => {
            setCopied(true);
            clearTimeout(clear.current);
            clear.current = setTimeout(() => setCopied(false), 1_500);
          });
        }}
        className={ICON_BUTTON}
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
