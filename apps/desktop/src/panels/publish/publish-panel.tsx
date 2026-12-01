"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import { PathStart } from "@/components/live/path-field";
import {
  Autocomplete,
  AutocompleteItem,
  AutocompleteList,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxInput,
} from "@/components/ui/combobox";
import { MorphLabel } from "@/components/ui/morph-label";
import { FOCUS, NUMBER, PILL_BUTTON } from "@/components/ui/styles";
import type { PanelData, PanelProps, Topic } from "../context";
import type { PathValue } from "../gauge/values";
import type { PublishConfig } from ".";
import { readJson, timeNow, writeJson } from "./json";
import { type FieldSuggestion, templateOf } from "./template";

/** Whether a message is still untouched: empty, `{}`, or the template last filled in. */
const untouched = (text: string, template: string | null): boolean =>
  text.trim() === "" || text.trim() === "{}" || text === template;

/** The message on `topic` with every field at zero, as JSON; null with no definition. */
async function templateText(
  data: PanelData,
  topic: string,
): Promise<string | null> {
  const made = await templateOf(topic, async (path) => {
    const answer = await data.ask<{ suggestions?: FieldSuggestion[] }>("plot", {
      check: path,
    });
    return answer instanceof ArrayBuffer ? [] : (answer.suggestions ?? []);
  });
  return made ? writeJson(made) : null;
}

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
  /** The template last filled in, so it is replaced, not a message someone wrote. */
  const templateRef = useRef<string | null>(null);
  const textRef = useRef(text);
  textRef.current = text;

  // Settings changed elsewhere (undo, another window) replace what is typed.
  useEffect(() => setText(config.value), [config.value]);

  const offered = topics.find((t) => t.name === topic);
  const schema = config.datatype?.trim() || offered?.schemaName || "";
  const read = useMemo(() => readJson(text), [text]);

  const commit = () => {
    if (text !== config.value) setConfig((c) => ({ ...c, value: text }));
  };

  // A topic chosen whose definition the source has: the message starts as its template,
  // every field at zero, as Foxglove's does, unless something was written already.
  const offeredSchema = offered?.schemaName ?? null;
  // biome-ignore lint/correctness/useExhaustiveDependencies: filled again only when the topic or its type changes
  useEffect(() => {
    if (!topic || !offeredSchema || !config.advancedView) return;
    if (!untouched(textRef.current, templateRef.current)) return;
    let alive = true;
    void templateText(data, topic)
      .then((made) => {
        if (!alive || !made) return;
        if (!untouched(textRef.current, templateRef.current)) return;
        templateRef.current = made;
        setText(made);
        setConfig((c) => ({ ...c, value: made }));
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [topic, offeredSchema, data]);

  const zeros = async () => {
    const made = await templateText(data, topic).catch(() => null);
    if (!made) {
      setOutcome({
        kind: "refused",
        why: `The source has no definition of ${topic}'s messages to fill in.`,
      });
      return;
    }
    templateRef.current = made;
    setText(made);
    setConfig((c) => ({ ...c, value: made }));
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
      <div className="flex shrink-0 items-center gap-2">
        <TopicField
          topics={topics}
          value={config.topicName ?? ""}
          onChange={(name) => setConfig((c) => ({ ...c, topicName: name }))}
        />
        {schema && (
          <span
            className="max-w-[35%] shrink truncate text-xs text-zinc-400"
            title={schema}
          >
            {schema}
          </span>
        )}
      </div>
      {offered && config.advancedView && (
        <div className="-my-1 flex shrink-0 items-center gap-1">
          <button
            type="button"
            data-testid="publish-zeros"
            onClick={() => void zeros()}
            title="Every field of the message at zero"
            className={`${PILL_BUTTON} -ml-2.5 px-2.5 text-[12px] text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900`}
          >
            Fill with zeros
          </button>
          <button
            type="button"
            onClick={() => void fill()}
            disabled={filling}
            title={`The latest message on ${topic}`}
            className={`${PILL_BUTTON} px-2.5 text-[12px] text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 disabled:opacity-50`}
          >
            <MorphLabel>
              {filling ? "Waiting for a message" : "Copy the latest"}
            </MorphLabel>
          </button>
        </div>
      )}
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

/** The topic to publish on: any the source offers, or a new one typed. */
function TopicField({
  topics,
  value,
  onChange,
}: {
  topics: readonly Topic[];
  value: string;
  onChange: (name: string) => void;
}) {
  return (
    <Autocomplete
      items={topics as Topic[]}
      itemToStringValue={(t: Topic) => t.name}
      value={value}
      onValueChange={onChange}
      openOnInputClick
    >
      <ComboboxInput
        aria-label="Topic"
        data-testid="publish-topic"
        placeholder="Topic, such as /cmd_vel"
        variant="pill"
        className="min-w-0 flex-1"
      />
      <ComboboxContent>
        <ComboboxEmpty>
          A new topic: it is advertised on publishing.
        </ComboboxEmpty>
        <AutocompleteList>
          {(t: Topic) => (
            <AutocompleteItem key={t.name} value={t}>
              <span className="min-w-0 flex-1 truncate">{t.name}</span>
              <span className="shrink-0 truncate text-[12px] text-zinc-400">
                {t.schemaName}
              </span>
            </AutocompleteItem>
          )}
        </AutocompleteList>
      </ComboboxContent>
    </Autocomplete>
  );
}
