"use client";

import { clsx } from "clsx";
import { useState } from "react";
import { MorphLabel } from "@/components/ui/morph-label";
import { SlidingThumb } from "@/components/ui/sliding-thumb";
import type { MachineParts } from "@/lib/datalink/client";
import { FIELD, PRIMARY, SECONDARY } from "./connect-form";
import { PartTitle } from "./page";

const PARTS: { parts: MachineParts; label: string; says: string }[] = [
  {
    parts: "simulated",
    label: "Simulated parts",
    says: "One of viam-server's fake components of each kind, so every page has something to show.",
  },
  {
    parts: "none",
    label: "No parts",
    says: "An empty viam-server, for hardware plugged into this computer. Add its parts on Configure.",
  },
];

/**
 * Makes a machine that this app runs on this computer: a name and what it starts
 * with. The name offered can be taken as it is with Enter; Escape goes back.
 */
export function NewMachineForm({
  suggested,
  onMake,
  onCancel,
}: {
  /** A name no machine has yet. */
  suggested: string;
  /** Resolves once the machine is made and asked for, or rejects saying why not. */
  onMake: (name: string, parts: MachineParts) => Promise<void>;
  onCancel: () => void;
}) {
  const [name, setName] = useState(suggested);
  const [parts, setParts] = useState<MachineParts>("simulated");
  const [making, setMaking] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const chosen = PARTS.find((choice) => choice.parts === parts) ?? PARTS[0];

  return (
    <form
      aria-label="New machine"
      className="mt-6"
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          onCancel();
        }
      }}
      onSubmit={(event) => {
        event.preventDefault();
        setMaking(true);
        setProblem(null);
        onMake(name, parts)
          .catch((error: unknown) => {
            setProblem(error instanceof Error ? error.message : String(error));
          })
          .finally(() => setMaking(false));
      }}
    >
      <PartTitle>New machine</PartTitle>
      <input
        aria-label="Name"
        placeholder="Name"
        autoComplete="off"
        spellCheck={false}
        // biome-ignore lint/a11y/noAutofocus: the form was asked for to type a name in
        autoFocus
        // The name offered is replaced by the first key typed.
        onFocus={(event) => event.currentTarget.select()}
        value={name}
        onChange={(event) => setName(event.target.value)}
        className={`${FIELD} mt-2 w-full`}
      />
      <fieldset className="relative isolate mt-3 flex w-fit rounded-full bg-zinc-100 p-0.5">
        <legend className="sr-only">What it starts with</legend>
        <SlidingThumb on={parts} />
        {PARTS.map((choice) => (
          <label
            key={choice.parts}
            className={clsx(
              "relative flex h-6 cursor-default items-center rounded-full px-2.5 text-xs has-focus-visible:ring-2 has-focus-visible:ring-indigo-300",
              choice.parts === parts
                ? "font-medium text-zinc-900"
                : "text-zinc-500 hover:text-zinc-900",
            )}
          >
            <input
              type="radio"
              name="machine-parts"
              value={choice.parts}
              checked={choice.parts === parts}
              onChange={() => setParts(choice.parts)}
              className="sr-only"
            />
            {choice.label}
          </label>
        ))}
      </fieldset>
      <p className="mt-2 text-pretty text-xs text-zinc-500">
        {chosen.says} viam-server runs it here, reachable from this computer
        only.
      </p>
      {problem && (
        <p role="alert" className="mt-2 text-xs text-red-600">
          {problem}
        </p>
      )}
      <div className="mt-4 flex gap-2">
        <button
          type="submit"
          disabled={making}
          className={`${PRIMARY} disabled:opacity-40`}
        >
          <MorphLabel>{making ? "Starting" : "Create and open"}</MorphLabel>
        </button>
        <button type="button" onClick={onCancel} className={SECONDARY}>
          Cancel
        </button>
      </div>
    </form>
  );
}
