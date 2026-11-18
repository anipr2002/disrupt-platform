"use client";

import { clsx } from "clsx";
import { useEffect, useState } from "react";
import type { DataLink, MachineSampling } from "@/lib/datalink/client";
import {
  encoderOf,
  hasRobotModule,
  sampleComponents,
} from "@/lib/workbench/config-parts";
import { isSampled, readingWords } from "@/lib/workbench/tuning";
import { FOCUS, NUMBER, PILL_BUTTON } from "../ui/styles";

type Adding =
  | { kind: "idle" }
  | { kind: "saving" }
  /** The configuration does not load Disrupt's module: its path is asked for. */
  | { kind: "path" }
  | { kind: "saved" }
  | { kind: "failed"; words: string };

/**
 * How the tuned motor's position reaches this app, which decides how finely a step is
 * measured, and, when it is read by this app and the configuration can be changed
 * here, one action that has Disrupt's sampler read it and its encoder on the machine.
 */
export function TuningSampling({
  link,
  motor,
  sampling,
  editProblem,
}: {
  link: DataLink;
  motor: string;
  sampling: MachineSampling | null;
  /** Why the configuration cannot be changed here, or null when it can. */
  editProblem: string | null;
}) {
  const sampled = isSampled(sampling, motor);
  const [adding, setAdding] = useState<Adding>({ kind: "idle" });
  const [path, setPath] = useState("");

  // Once the sampler reads it, what was said about adding it is done with.
  useEffect(() => {
    if (sampled) setAdding({ kind: "idle" });
  }, [sampled]);

  const add = async (modulePath: string | null) => {
    setAdding({ kind: "saving" });
    try {
      const { text } = await link.config();
      if (modulePath === null && !hasRobotModule(text)) {
        setAdding({ kind: "path" });
        return;
      }
      const encoder = encoderOf(text, motor);
      const changed = sampleComponents(
        text,
        encoder ? [motor, encoder] : [motor],
        modulePath,
      );
      if ("problem" in changed) {
        setAdding({ kind: "failed", words: changed.problem });
        return;
      }
      await link.saveConfig(changed.text);
      setAdding({ kind: "saved" });
    } catch (error) {
      setAdding({
        kind: "failed",
        words: error instanceof Error ? error.message : String(error),
      });
    }
  };

  const offered = !sampled && editProblem === null;
  return (
    <div data-testid="tuning-sampling" className="flex flex-col gap-2">
      <p
        data-testid="tuning-reading"
        data-sampled={sampled}
        className="text-pretty text-zinc-500"
      >
        {readingWords(sampling, motor)}
      </p>
      {offered && adding.kind === "saved" && (
        <p className="text-pretty text-zinc-500">
          Added to the configuration. Sampling starts once viam-server has
          started the sampler.
        </p>
      )}
      {offered && adding.kind === "path" && (
        <form
          className="flex flex-col gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            void add(path);
          }}
        >
          <label
            htmlFor={`module-path-${motor}`}
            className="text-pretty text-zinc-500"
          >
            This machine does not load Disrupt's module. Where is{" "}
            <code className={NUMBER}>disrupt-robot</code> on it?
          </label>
          <input
            id={`module-path-${motor}`}
            autoComplete="off"
            spellCheck={false}
            placeholder="/path/to/disrupt-robot"
            value={path}
            onChange={(event) => setPath(event.target.value)}
            className={`h-8 min-w-0 rounded-lg bg-zinc-100 px-2.5 text-zinc-900 placeholder:text-zinc-400 ${NUMBER} ${FOCUS}`}
          />
          <button
            type="submit"
            className={clsx(
              PILL_BUTTON,
              "self-start bg-zinc-900 px-3.5 font-medium text-white hover:bg-zinc-700",
            )}
          >
            Add the module and sample
          </button>
        </form>
      )}
      {offered &&
        (adding.kind === "idle" ||
          adding.kind === "saving" ||
          adding.kind === "failed") && (
          <button
            type="button"
            disabled={adding.kind === "saving"}
            onClick={() => void add(null)}
            className={clsx(
              PILL_BUTTON,
              "self-start bg-zinc-100 px-3.5 text-zinc-700 hover:bg-zinc-200 disabled:opacity-50",
            )}
          >
            Sample on the machine
          </button>
        )}
      {adding.kind === "failed" && (
        <p className="text-red-600">{adding.words}</p>
      )}
    </div>
  );
}
