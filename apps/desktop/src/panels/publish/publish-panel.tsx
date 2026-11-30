"use client";

import { useEffect, useMemo, useState } from "react";
import { PathStart } from "@/components/live/path-field";
import { FOCUS, NUMBER, PILL_BUTTON } from "@/components/ui/styles";
import type { PanelProps } from "../context";
import type { PathValue } from "../gauge/values";
import type { PublishConfig } from ".";
import { readJson, timeNow, writeJson } from "./json";

type Outcome =
  | { kind: "published"; at: string; schema: string }
  | { kind: "refused"; why: string };

/**
 * A message written as JSON, published on a topic at a press. The type is the one set,
 * else the topic's own. A topic the source offers can fill the message from its latest.
 */
export default function PublishPanel({ context }: PanelProps<PublishConfig>) {
  const { config, setConfig, act, topics, data } = context;
  const topic = config.topicName?.trim() ?? "";
  const [text, setText] = useState(config.value);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const [busy, setBusy] = useState(false);
  const [filling, setFilling] = useState(false);

  // Settings changed elsewhere (undo, another window) replace what is typed.
  useEffect(() => setText(config.value), [config.value]);

  const offered = topics.find((t) => t.name === topic);
  const schema = config.datatype?.trim() || offered?.schemaName || "";
  const read = useMemo(() => readJson(text), [text]);

  const commit = () => {
    if (text !== config.value) setConfig((c) => ({ ...c, value: text }));
  };

  const publish = async () => {
    if (!act || !topic) return;
    const message = config.advancedView ? read : readJson(config.value);
    if (!message.ok) return;
    commit();
    setBusy(true);
    try {
      await act.publish(topic, schema || undefined, message.value);
      setOutcome({ kind: "published", at: timeNow(), schema });
    } catch (error) {
      setOutcome({
        kind: "refused",
        why: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setBusy(false);
    }
  };

  const fill = async () => {
    if (!offered) return;
    setFilling(true);
    try {
      data.want([topic]);
      const answer = await data.ask<{ values?: PathValue[] }>("values", {
        paths: [topic],
        most: 32,
        after: "0",
      });
      const value =
        answer instanceof ArrayBuffer ? undefined : answer.values?.[0];
      if (value?.found) {
        const next = writeJson(value.value);
        setText(next);
        setConfig((c) => ({ ...c, value: next }));
      } else {
        setOutcome({
          kind: "refused",
          why:
            value?.problem ??
            `Nothing came on ${topic} within a second to copy.`,
        });
      }
    } catch (error) {
      setOutcome({
        kind: "refused",
        why: error instanceof Error ? error.message : String(error),
      });
    } finally {
      data.want([]);
      setFilling(false);
    }
  };

  if (!act) {
    return (
      <p className="px-3 py-2 text-[13px] text-zinc-500">
        Publish needs a live connection that can publish.
      </p>
    );
  }

  if (topic === "") {
    return (
      <PathStart
        words="Publish messages on a topic, one the source offers or a new one."
        wants="topic"
        topics={topics}
        newWords="new topic"
        onCommit={(next) => setConfig((now) => ({ ...now, topicName: next }))}
      />
    );
  }

  return (
    <div
      data-testid="publish"
      className="flex size-full flex-col gap-2 overflow-hidden px-3 py-2 text-[13px]"
    >
      <div className="flex shrink-0 items-baseline gap-2">
        <span className="min-w-0 truncate text-zinc-900">
          {topic || "Choose a topic in settings"}
        </span>
        {schema && (
          <span className="min-w-0 truncate text-xs text-zinc-400">
            {schema}
          </span>
        )}
        {offered && config.advancedView && (
          <button
            type="button"
            onClick={() => void fill()}
            disabled={filling}
            className={`${PILL_BUTTON} ml-auto px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 disabled:opacity-50`}
          >
            {filling ? "Waiting for a message" : "Copy the latest"}
          </button>
        )}
      </div>
      {config.advancedView && (
        <textarea
          aria-label="Message as JSON"
          value={text}
          spellCheck={false}
          onChange={(event) => setText(event.target.value)}
          onBlur={commit}
          onKeyDown={(event) => {
            if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
              event.preventDefault();
              void publish();
            }
          }}
          className={`min-h-0 flex-1 resize-none rounded-xl bg-zinc-50 p-2.5 text-[12px] text-zinc-900 ${NUMBER} ${FOCUS}`}
        />
      )}
      {config.advancedView && !read.ok && (
        <p className="shrink-0 text-red-700">{read.problem}</p>
      )}
      <div className="flex shrink-0 items-center gap-3">
        <button
          type="button"
          data-testid="publish-button"
          title={config.buttonTooltip || undefined}
          onClick={() => void publish()}
          disabled={busy || !topic || (config.advancedView && !read.ok)}
          className={`${PILL_BUTTON} bg-zinc-900 px-3.5 font-medium text-white hover:bg-zinc-700 disabled:opacity-40`}
        >
          {config.buttonText || "Publish"}
        </button>
        {outcome?.kind === "published" && (
          <span className="min-w-0 truncate text-zinc-500">
            Published at <span className={NUMBER}>{outcome.at}</span>
          </span>
        )}
        {config.advancedView && (
          <span className="ml-auto hidden text-xs text-zinc-400 sm:inline">
            ⌘ Enter publishes
          </span>
        )}
      </div>
      {outcome?.kind === "refused" && (
        <p role="alert" className="shrink-0 text-pretty text-red-700">
          {outcome.why}
        </p>
      )}
    </div>
  );
}
