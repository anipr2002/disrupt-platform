"use client";

import { clsx } from "clsx";
import { type UpdateState, updateWords } from "@/lib/workbench/updates";
import { DownloadIcon } from "../icons/bulk.generated";
import { FOCUS, PILL_BUTTON, PRESS } from "../ui/styles";

interface Props {
  state: UpdateState;
  /** Whether restarting must wait, while Stop is on screen (`restartHeld`). */
  held: boolean;
  onRestart: () => void;
}

/**
 * At the foot of the sidebar, once a new release of the app is downloaded: its version
 * and the restart that installs it. Nothing shows before then, and nothing moves or
 * calls for attention: the update waits for the person, and while Stop is on screen it
 * says so and offers no restart. Collapsed to icons, the sidebar keeps only an icon
 * that says the same in its title.
 */
export function UpdateLine({ state, held, onRestart }: Props) {
  const words = updateWords(state, held);
  if (!words) return null;
  const title = words.action ? `${words.text}. ${words.action}` : words.text;
  return (
    <div data-testid="update" data-update={state.kind} className="text-xs">
      <div className="flex flex-col items-start gap-1.5 px-2 text-zinc-500 max-xl:hidden">
        <p>{words.text}</p>
        {words.action && (
          <button
            type="button"
            tabIndex={0}
            onClick={onRestart}
            className={clsx(
              PILL_BUTTON,
              "h-6 bg-zinc-100 px-2.5 text-xs font-medium text-zinc-900 hover:bg-zinc-200",
            )}
          >
            {words.action}
          </button>
        )}
      </div>
      <div className="hidden justify-center max-xl:flex">
        {words.action ? (
          <button
            type="button"
            tabIndex={0}
            onClick={onRestart}
            aria-label={title}
            title={title}
            className={clsx(
              "flex size-8 items-center justify-center rounded-lg text-zinc-500 hover:bg-zinc-50 hover:text-zinc-900",
              PRESS,
              FOCUS,
            )}
          >
            <DownloadIcon className="size-4" />
          </button>
        ) : (
          <span
            title={title}
            className="flex size-8 items-center justify-center text-zinc-400"
          >
            <DownloadIcon className="size-4" />
            <span className="sr-only">{title}</span>
          </span>
        )}
      </div>
    </div>
  );
}
