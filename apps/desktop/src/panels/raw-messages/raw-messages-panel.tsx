"use client";

import { useEffect, useMemo, useRef } from "react";
import { TriangleArrowRight2Icon } from "@/components/icons/bulk.generated";
import { RawRenderer } from "@/components/live/raw-renderer";
import { FOCUS, NUMBER, PILL_BUTTON } from "@/components/ui/styles";
import { startTopicDrag } from "@/lib/dashboard/topic-drag";
import {
  type MessageNode,
  type Opened,
  readLatest,
  type WireLatest,
} from "@/lib/live/bridge";
import { clockText } from "@/lib/live/topics";
import { openedFor } from "@/lib/live/tree";
import type { PanelProps } from "../context";
import { useResolvedPath } from "../variables";
import type { RawMessagesConfig } from ".";
import { hasRows, labelOf, openedForSteps, partOf, readPath } from "./path";

/** How long to wait before asking again after the engine could not answer. */
const RETRY_MS = 1000;
/** How often a panel not on screen looks whether it is shown again. */
const HIDDEN_LOOK_MS = 250;

const utcOffsetMinutes = () => -new Date().getTimezoneOffset();

/** Whether `element` is on screen: not in a tab that is not shown. */
function onScreen(element: HTMLElement): boolean {
  return typeof element.checkVisibility === "function"
    ? element.checkVisibility({ visibilityProperty: true })
    : element.getClientRects().length > 0;
}

/**
 * Raw Messages: a topic's latest message, or the part of it its path names, decoded in
 * Rust and cut down for the screen, as the tree `components/live` draws. Arrays and
 * bytes show their length and open on request, a hundred elements at a time.
 *
 * It asks Raw Messages' processor for a newer message than the one it shows, answered
 * as soon as one arrives (or after a second without), then asks again on the next
 * frame; so it draws no more often than the screen does, and never queues. What it
 * shows is written into the page, not through React.
 */
export default function RawMessagesPanel({
  context,
}: PanelProps<RawMessagesConfig>) {
  const { config, data, setConfig } = context;
  const topicPath = useResolvedPath(
    context.variables,
    typeof config.topicPath === "string" ? config.topicPath : "",
  );
  const asked = useMemo(() => readPath(topicPath), [topicPath]);
  const stepsKey = JSON.stringify(asked.steps);

  const schemaOf = useRef((_: string): string => "");
  schemaOf.current = (name) =>
    context.topics.find((t) => t.name === name)?.schemaName ?? "";
  const treeRef = useRef<HTMLDivElement>(null);
  const iconRef = useRef<HTMLSpanElement>(null);
  const headRef = useRef<HTMLParagraphElement>(null);
  const noteRef = useRef<HTMLParagraphElement>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: the key says when the steps changed
  useEffect(() => {
    const tree = treeRef.current;
    const head = headRef.current;
    const note = noteRef.current;
    const topic = asked.topic;
    if (!tree || !head || !note || topic === "") return;
    const steps = asked.steps;
    let stopped = false;
    let after: bigint | null = null;
    // Set when what is asked for changed, so the next ask takes the message held now.
    let refresh = false;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let frame = 0;
    // Whether the part shown is one value, drawn under its name as a field of its own.
    let wrapped = false;

    const say = (words: string) => {
      if (note.textContent !== words) note.textContent = words;
      note.hidden = words === "";
    };
    const renderer = new RawRenderer(
      tree,
      () => iconRef.current?.firstElementChild?.cloneNode(true) ?? null,
      () => {
        refresh = true;
      },
    );
    /** What the person opened in the part shown, as paths into the whole message. */
    const opened = (): Opened[] => {
      const prefix = steps.map(String);
      const inPart = openedFor(renderer.tree).flatMap((open) => {
        if (!wrapped) return [{ ...open, path: [...prefix, ...open.path] }];
        if (open.path.length === 0) return [];
        return [{ ...open, path: [...prefix, ...open.path.slice(1)] }];
      });
      return [...openedForSteps(steps), ...inPart];
    };

    // A field's name dragged out carries its path, onto a Plot or the dashboard.
    const press = (event: PointerEvent) => {
      const target = event.target as HTMLElement | null;
      const row = target?.closest<HTMLElement>('[role="treeitem"]');
      if (!row || !target?.closest("[data-label]")) return;
      // A name is grabbed, not selected; values stay selectable to copy.
      event.preventDefault();
      const key = row.dataset.key ?? "";
      const inPart = key === "" ? [] : key.split("\u0001");
      const path = [
        ...steps.map(String),
        ...(wrapped ? inPart.slice(1) : inPart),
      ]
        .map((step) => (/^\d+$/.test(step) ? `[${step}]` : `.${step}`))
        .join("");
      startTopicDrag(event, {
        topic,
        schema: schemaOf.current(topic),
        path: `${topic}${path}`,
        numeric: row.dataset.kind === "number" || row.dataset.kind === "bool",
      });
    };
    tree.addEventListener("pointerdown", press);
    data.want([topic]);
    const restarts = (
      data as { onRestart?: (listener: () => void) => () => void }
    ).onRestart;
    // Started over: the message shown is from before, and the next is asked afresh.
    const restarted = restarts?.call(data, () => {
      after = null;
      refresh = true;
    });

    const ask = () => {
      if (stopped) return;
      if (!onScreen(tree)) {
        timer = setTimeout(ask, HIDDEN_LOOK_MS);
        return;
      }
      const since = refresh ? null : after;
      refresh = false;
      const open = opened();
      data
        .ask<WireLatest>("raw_messages", {
          topic,
          ...(since === null ? {} : { after: since.toString() }),
          ...(open.length > 0 ? { open } : {}),
        })
        .then((answer) => {
          if (stopped || answer instanceof ArrayBuffer) return;
          const latest = readLatest(answer);
          if (latest.seq !== null) after = latest.seq;
          if (latest.message) {
            const part = partOf(latest.message, steps);
            if (part === null) {
              renderer.clear();
              say(
                `The latest message on ${topic} has no ${steps.map((s) => (typeof s === "number" ? `[${s}]` : `.${s}`)).join("")}.`,
              );
            } else {
              wrapped = !hasRows(part);
              const shown: MessageNode = wrapped
                ? { t: "message", fields: [[labelOf(steps), part]] }
                : part;
              renderer.show(shown);
              say(
                asked.unfollowed
                  ? `${asked.unfollowed} is not applied yet: this is the message before it.`
                  : "",
              );
            }
          } else if (latest.problem) {
            say(`This message cannot be decoded: ${latest.problem}`);
          } else if (latest.seq === null) {
            say("No message yet.");
          }
          if (latest.receivedNs !== null) {
            head.textContent = `${clockText(latest.receivedNs, utcOffsetMinutes())}${
              latest.bytes === null
                ? ""
                : ` · ${latest.bytes.toLocaleString("en-US")} bytes`
            }`;
          }
          frame = requestAnimationFrame(ask);
        })
        .catch((error: unknown) => {
          if (stopped) return;
          say(error instanceof Error ? error.message : String(error));
          timer = setTimeout(ask, RETRY_MS);
        });
    };
    ask();
    return () => {
      stopped = true;
      restarted?.();
      if (timer) clearTimeout(timer);
      cancelAnimationFrame(frame);
      tree.removeEventListener("pointerdown", press);
      renderer.dispose();
    };
  }, [data, asked.topic, stepsKey]);

  if (asked.topic === "") {
    const choices = context.topics.slice(0, 12);
    return (
      <div className="flex size-full flex-col items-center justify-center gap-3 px-6 text-center">
        <p className="text-[13px] text-pretty text-zinc-500">
          {choices.length > 0
            ? "Choose a topic."
            : "The source has no topics yet."}
        </p>
        <div className="flex max-w-md flex-wrap justify-center gap-1.5">
          {choices.map((choice) => (
            <button
              key={choice.name}
              type="button"
              onClick={() =>
                setConfig((now) => ({ ...now, topicPath: choice.name }))
              }
              className={`${PILL_BUTTON} bg-zinc-100 px-3 text-zinc-700 hover:bg-zinc-200 ${FOCUS}`}
            >
              {choice.name}
            </button>
          ))}
        </div>
      </div>
    );
  }

  return (
    <div data-testid="raw-messages" className="flex size-full flex-col">
      <span ref={iconRef} hidden>
        <TriangleArrowRight2Icon className="size-2.5" />
      </span>
      <p
        ref={headRef}
        data-testid="raw-received"
        title="When this app received the message, and its size"
        className={`h-6 shrink-0 truncate px-3 pt-1 text-[11px] text-zinc-400 ${NUMBER}`}
      />
      <p
        ref={noteRef}
        data-testid="raw-note"
        hidden
        className="px-3 py-1 text-[13px] text-zinc-500"
      />
      <div
        ref={treeRef}
        role="tree"
        aria-label={`Latest message on ${topicPath}`}
        data-testid="raw-tree"
        className="min-h-0 flex-1 overflow-auto pb-3 [&_[data-label]]:cursor-grab"
      />
    </div>
  );
}
