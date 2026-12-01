"use client";

import { useEffect, useRef } from "react";
import { readLatest, type WireLatest } from "@/lib/live/bridge";
import type { PanelData, PanelRestarts } from "@/lib/live/panel-data";
import { clockText } from "@/lib/live/topics";
import { openedFor } from "@/lib/live/tree";
import { TriangleArrowRight2Icon } from "../icons/bulk/triangle-arrow-right-2";
import { NUMBER } from "../ui/styles";
import { RawRenderer } from "./raw-renderer";

/** How long to wait before asking again after the engine could not answer. */
const RETRY_MS = 1000;
/** How often a panel in a hidden tab looks whether it is shown again. */
const HIDDEN_LOOK_MS = 250;

const utcOffsetMinutes = () => -new Date().getTimezoneOffset();

/** Whether `element` is on screen: not in a tab that is not shown. */
function shown(element: HTMLElement): boolean {
  return typeof element.checkVisibility === "function"
    ? element.checkVisibility({ visibilityProperty: true })
    : element.getClientRects().length > 0;
}

/**
 * Raw Messages: a topic's latest message, decoded in Rust and cut down for the screen,
 * as a tree that changes as messages arrive. Every field of a message is there; arrays
 * and bytes show their length and open on request, a hundred elements at a time.
 *
 * The panel wants its topic and asks Raw Messages' processor (`raw_messages`) for a
 * newer message than the one it shows, which it answers as soon as one arrives (or
 * after a second without), then asks again on the next frame; so it draws no more often
 * than the screen does, and never queues. After a seek or a new source it asks for the
 * latest message again. What it shows is written into the page directly, not through
 * React.
 */
export function RawMessagesPanel({
  data,
  topic,
}: {
  data: PanelData & PanelRestarts;
  topic: string;
}) {
  const treeRef = useRef<HTMLDivElement>(null);
  const iconRef = useRef<HTMLSpanElement>(null);
  const headRef = useRef<HTMLParagraphElement>(null);
  const noteRef = useRef<HTMLParagraphElement>(null);

  useEffect(() => {
    const tree = treeRef.current;
    const head = headRef.current;
    const note = noteRef.current;
    if (!tree || !head || !note) return;
    let stopped = false;
    let after: bigint | null = null;
    // Set when what is asked for changed, so the next ask takes the message held now.
    let refresh = false;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let frame = 0;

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

    data.want([topic]);
    // Started over: the message shown is from before, and the next is asked afresh.
    const restarted = data.onRestart(() => {
      after = null;
      refresh = true;
    });

    const ask = () => {
      if (stopped) return;
      // A panel in a tab not shown asks for nothing until it is shown again.
      if (!shown(tree)) {
        timer = setTimeout(ask, HIDDEN_LOOK_MS);
        return;
      }
      const since = refresh ? null : after;
      refresh = false;
      const open = openedFor(renderer.tree);
      data
        .ask<WireLatest>("raw_messages", {
          topic,
          ...(since === null ? {} : { after: since.toString() }),
          ...(open.length > 0 ? { open } : {}),
        })
        .then((answer) => {
          if (stopped) return;
          if (answer instanceof ArrayBuffer) return;
          const latest = readLatest(answer);
          if (latest.seq !== null) after = latest.seq;
          if (latest.message) {
            renderer.show(latest.message);
            say("");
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
      restarted();
      if (timer) clearTimeout(timer);
      cancelAnimationFrame(frame);
      renderer.dispose();
    };
  }, [data, topic]);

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
        aria-label={`Latest message on ${topic}`}
        data-testid="raw-tree"
        className="min-h-0 flex-1 overflow-auto pb-3"
      />
    </div>
  );
}
