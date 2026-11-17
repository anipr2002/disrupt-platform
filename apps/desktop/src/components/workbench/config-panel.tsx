"use client";

import { clsx } from "clsx";
import { useEffect, useState } from "react";
import type { DataLink, MachineConfig } from "@/lib/datalink/client";
import { configProblem, isSaveKey } from "@/lib/workbench/config";
import { XIcon } from "../icons/bulk.generated";
import { FOCUS, ICON_BUTTON, NUMBER, PRESS } from "../ui/styles";
import { ConfigComponents } from "./config-components";

/** The panel's element id, for whatever opens it. */
export const CONFIG_PANEL_ID = "config-panel";

interface Props {
  link: DataLink;
  /** Read again from the file each time the panel opens. */
  open: boolean;
  /** Whether ⌘S (macOS) or Ctrl+S saves. */
  mac: boolean;
  onClose: () => void;
}

const PRIMARY = `h-8 rounded-full bg-zinc-900 px-3.5 text-[13px] font-medium text-white hover:bg-zinc-700 disabled:opacity-40 ${PRESS} ${FOCUS}`;
const SECONDARY = `h-8 rounded-full bg-zinc-100 px-3.5 text-[13px] text-zinc-700 hover:bg-zinc-200 ${PRESS} ${FOCUS}`;

type Said = { words: string; trouble: boolean } | null;

/**
 * The configuration file of a machine this app ran, to edit and save, with its
 * components listed above it to add one by its kind or take one out. viam-server
 * notices the saved file and applies it by itself; its log, under the plots, says how
 * that went.
 */
export function ConfigPanel({ link, open, mac, onClose }: Props) {
  const [loaded, setLoaded] = useState<MachineConfig | null>(null);
  const [draft, setDraft] = useState("");
  const [said, setSaid] = useState<Said>(null);
  const [saving, setSaving] = useState(false);
  const changed = loaded !== null && draft !== loaded.text;

  // Read afresh on opening, unless there are changes not yet saved.
  // biome-ignore lint/correctness/useExhaustiveDependencies: only opening reads the file again
  useEffect(() => {
    if (!open || changed) return;
    let current = true;
    link
      .config()
      .then((config) => {
        if (!current) return;
        setLoaded(config);
        setDraft(config.text);
        setSaid(null);
      })
      .catch((error: unknown) => {
        if (current) setSaid({ words: message(error), trouble: true });
      });
    return () => {
      current = false;
    };
  }, [open, link]);

  const save = async () => {
    const problem = configProblem(draft);
    if (problem) {
      setSaid({ words: problem, trouble: true });
      return;
    }
    setSaving(true);
    try {
      await link.saveConfig(draft);
      setLoaded((before) => before && { ...before, text: draft });
      setSaid({
        words: "Saved. viam-server applies it by itself; its log says how.",
        trouble: false,
      });
    } catch (error) {
      setSaid({ words: message(error), trouble: true });
    } finally {
      setSaving(false);
    }
  };

  return (
    <aside
      id={CONFIG_PANEL_ID}
      aria-label="Configuration"
      className="flex h-full w-96 flex-col gap-3 border-l border-zinc-100 px-4 pt-3 pb-4 text-[13px]"
    >
      <header className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <h2 className="text-[15px] font-semibold tracking-tighter text-zinc-900">
            Configuration
          </h2>
          <p
            data-testid="config-path"
            className="break-all text-zinc-500"
            title={loaded?.path}
          >
            {loaded?.path ?? "Reading…"}
          </p>
        </div>
        <button
          type="button"
          aria-label="Close configuration"
          onClick={onClose}
          className={`-mr-1 ${ICON_BUTTON}`}
        >
          <XIcon className="size-3.5" />
        </button>
      </header>

      <ConfigComponents
        text={draft}
        disabled={loaded === null}
        onChange={(text) => {
          setDraft(text);
          setSaid(null);
        }}
      />

      <textarea
        aria-label="Configuration file"
        spellCheck={false}
        autoComplete="off"
        autoCapitalize="off"
        value={draft}
        disabled={loaded === null}
        onChange={(event) => {
          setDraft(event.target.value);
          setSaid(null);
        }}
        onKeyDown={(event) => {
          if (!isSaveKey(event, mac)) return;
          event.preventDefault();
          void save();
        }}
        className={`min-h-0 flex-1 resize-none rounded-xl bg-zinc-50 p-3 text-[12px] leading-5 text-zinc-900 ${NUMBER} ${FOCUS}`}
      />

      <div className="flex items-center gap-2">
        <button
          type="button"
          disabled={!changed || saving}
          onClick={() => void save()}
          title={`Save (${mac ? "⌘S" : "Ctrl+S"})`}
          className={PRIMARY}
        >
          {saving ? "Saving…" : "Save"}
        </button>
        {changed && (
          <button
            type="button"
            onClick={() => {
              if (loaded) setDraft(loaded.text);
              setSaid(null);
            }}
            className={SECONDARY}
          >
            Undo changes
          </button>
        )}
      </div>
      <output
        data-testid="config-said"
        data-trouble={said?.trouble ?? false}
        className={clsx(
          "min-h-5 break-words",
          said?.trouble ? "text-red-600" : "text-zinc-500",
        )}
      >
        {said?.words ?? (changed ? "Not saved yet" : "")}
      </output>
    </aside>
  );
}

const message = (error: unknown) =>
  error instanceof Error ? error.message : String(error);
