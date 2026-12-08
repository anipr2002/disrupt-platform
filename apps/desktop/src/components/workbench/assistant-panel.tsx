"use client";

import { BorderBeam } from "border-beam";
import { BotAvatar } from "bot-avatars";
import { clsx } from "clsx";
import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { AgentCall, CodingAgent, DataLink } from "@/lib/datalink/client";
import {
  ASSISTANT_AGENT_KEY,
  ASSISTANT_MODEL_KEY,
  askingFor,
  chosenModel,
  type Exchange,
  isSendKey,
  keepChoice,
  type ModelChoice,
  type ModelList,
  modelChange,
  parseChoice,
  revealNext,
  type ThinkingPart,
  type Transcript,
  TranscriptBuilder,
} from "@/lib/workbench/assistant";
import {
  attach,
  onAskAbout,
  type SaidSlice,
  type Slice,
  splitSaid,
  withSlices,
} from "@/lib/workbench/assistant-slice";
import { parseMarkdown } from "@/lib/workbench/markdown";
import { AGENT_NAMES } from "@/lib/workbench/usage-limits";
import { ArrowRight2Icon } from "../icons/bulk/arrow-right-2";
import { ArrowUp1Icon } from "../icons/bulk/arrow-up-1";
import { CheckIcon } from "../icons/bulk/check";
import { CopyIcon } from "../icons/bulk/copy";
import { PlusIcon } from "../icons/bulk/plus";
import { StopIcon } from "../icons/bulk/stop";
import { XIcon } from "../icons/bulk/x";
import { InlineCode } from "../ui/inline-code";
import { FOCUS, ICON_BUTTON, NUMBER, PRESS } from "../ui/styles";
import { MarkdownView } from "./assistant/markdown-view";
import { ModelPicker } from "./assistant/model-picker";
import { Orb } from "./assistant/orb";
import { ToolCard } from "./assistant/tool-card";

/** The id of the panel, for the buttons that show and hide it. */
export const ASSISTANT_PANEL_ID = "assistant-panel";

/** What can be asked first, when nothing has been. */
const STARTERS = [
  "Which topics are slow, quiet or failing to decode?",
  "What is the source publishing, and how fast?",
  "Which signals moved the most in the last 10 s?",
  "What is failing on the machine?",
];

const NOTHING: Transcript = { exchanges: [], ended: null, answering: false };

interface Props {
  /** The engine's link; the assistant is started by the engine. */
  link: DataLink | null;
  /** Whether the panel is shown, to take the keyboard when it opens. */
  shown: boolean;
  /** Changes each time the panel is opened to be typed into. */
  focusAsk: number;
  onHide: () => void;
  mac: boolean;
  /** Agents' calls waiting on the operator, to answer the assistant's here. */
  asking: readonly AgentCall[];
  onDecide: (call: number, allow: boolean) => void;
}

/** Whether the person asked for less motion, followed as it changes. */
function useReducedMotion(): boolean {
  const [reduced, setReduced] = useState(false);
  useEffect(() => {
    const query = window.matchMedia?.("(prefers-reduced-motion: reduce)");
    if (!query) return;
    setReduced(query.matches);
    const changed = (event: MediaQueryListEvent) => setReduced(event.matches);
    query.addEventListener("change", changed);
    return () => query.removeEventListener("change", changed);
  }, []);
  return reduced;
}

/**
 * The assistant built into the app: the person's own Claude Code or Codex, started by
 * the engine with the sign-in it already has, using this app's tools under the rules
 * on Agents. One conversation, on the model chosen in the prompt box; nothing is
 * started until something is asked.
 */
export function AssistantPanel({
  link,
  shown,
  focusAsk,
  onHide,
  mac,
  asking,
  onDecide,
}: Props) {
  const [choice, setChoice] = useState<ModelChoice>({
    agent: "claude",
    model: null,
  });
  const [lists, setLists] = useState<Partial<Record<CodingAgent, ModelList>>>(
    {},
  );
  const [conversation, setConversation] = useState<number | null>(null);
  /** The agent the conversation going was started with. */
  const talkingWith = useRef<ModelChoice | null>(null);
  const [transcript, setTranscript] = useState<Transcript>(NOTHING);
  const [problem, setProblem] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  /** Slices of time handed over to ask about, sent with the next question. */
  const [slices, setSlices] = useState<Slice[]>([]);
  const [sending, setSending] = useState(false);
  const box = useRef<HTMLTextAreaElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const stuckToEnd = useRef(true);
  const reduced = useReducedMotion();

  useEffect(() => {
    try {
      const kept =
        localStorage.getItem(ASSISTANT_MODEL_KEY) ??
        localStorage.getItem(ASSISTANT_AGENT_KEY);
      setChoice(parseChoice(kept));
    } catch {
      // No storage: Claude Code's default, until chosen.
    }
  }, []);

  // Asks an agent's program which models it offers, once for each engine, and again
  // after it failed to say. An answer through a link since replaced is dropped: the
  // old link fails what it had pending as it closes, which is no news of this one.
  const asked = useRef<Partial<Record<CodingAgent, boolean>>>({});
  const current = useRef(link);
  const listModels = useCallback(
    (agent: CodingAgent) => {
      if (!link || asked.current[agent]) return;
      asked.current[agent] = true;
      setLists((now) => ({ ...now, [agent]: { state: "asking" } }));
      link.assistantModels(agent).then(
        (models) => {
          if (current.current !== link) return;
          setLists((now) => ({ ...now, [agent]: { state: "listed", models } }));
        },
        (error: unknown) => {
          if (current.current !== link) return;
          asked.current[agent] = false;
          setLists((now) => ({
            ...now,
            [agent]: {
              state: "failed",
              problem: error instanceof Error ? error.message : String(error),
            },
          }));
        },
      );
    },
    [link],
  );

  // A new link is a new engine: the conversation and the lists went with the old one.
  // Declared before the effects that ask, so it clears before they ask again.
  useEffect(() => {
    current.current = link;
    setConversation(null);
    talkingWith.current = null;
    setTranscript(NOTHING);
    asked.current = {};
    setLists({});
  }, [link]);

  // The chosen agent's models are asked for once the panel is first shown, so the
  // prompt box can name the model rather than the agent.
  useEffect(() => {
    if (shown) listModels(choice.agent);
  }, [shown, choice.agent, listModels]);

  // Reads the conversation's events as they come, until its program has gone, and
  // draws what they change at most once a frame.
  useEffect(() => {
    if (!link || conversation === null) return;
    let live = true;
    let after = 0;
    let frame = 0;
    const builder = new TranscriptBuilder();
    setTranscript(NOTHING);
    const draw = () => {
      frame = 0;
      if (live) setTranscript(builder.snapshot());
    };
    const readOn = async () => {
      while (live) {
        const read = await link.readAssistant(conversation, after);
        if (!live) return;
        after = read.next;
        builder.apply(read.events);
        if (frame === 0) frame = requestAnimationFrame(draw);
        if (read.events.some((event) => event.kind === "ended")) return;
      }
    };
    readOn().catch((error: unknown) => {
      if (live)
        setProblem(error instanceof Error ? error.message : String(error));
    });
    return () => {
      live = false;
      cancelAnimationFrame(frame);
    };
  }, [link, conversation]);

  useEffect(() => {
    if (shown && focusAsk > 0) box.current?.focus();
  }, [shown, focusAsk]);

  // A slice handed over from the plots or the timeline waits in the box for the
  // question about it.
  useEffect(
    () => onAskAbout((slice) => setSlices((held) => attach(held, slice))),
    [],
  );

  // Kept at the newest words while they come, unless the person scrolled back.
  // biome-ignore lint/correctness/useExhaustiveDependencies: follows each change drawn
  useLayoutEffect(() => {
    const element = scroller.current;
    if (element && stuckToEnd.current) element.scrollTop = element.scrollHeight;
  }, [transcript]);

  const forget = useCallback(() => {
    if (link && conversation !== null) {
      void link.closeAssistant(conversation).catch(() => {});
    }
    setConversation(null);
    talkingWith.current = null;
    setTranscript(NOTHING);
    setProblem(null);
    box.current?.focus();
  }, [link, conversation]);

  const choose = (next: ModelChoice) => {
    const going = talkingWith.current;
    const change = going ? modelChange(going, next) : "nothing";
    if (change === "restart") forget();
    if (change === "set" && link && conversation !== null && next.model) {
      talkingWith.current = next;
      link
        .setAssistantModel(conversation, next.model)
        .catch((error: unknown) =>
          setProblem(error instanceof Error ? error.message : String(error)),
        );
    }
    setChoice(next);
    listModels(next.agent);
    try {
      localStorage.setItem(ASSISTANT_MODEL_KEY, keepChoice(next));
    } catch {
      // Kept for this window only.
    }
  };

  const send = async (said?: string) => {
    const text = (said ?? draft).trim();
    if (!link || !text || sending) return;
    setSending(true);
    setProblem(null);
    try {
      let going = transcript.ended === null ? conversation : null;
      if (going === null) {
        going = await link.startAssistant(choice.agent, choice.model);
        talkingWith.current = choice;
        setConversation(going);
      }
      await link.sayToAssistant(going, withSlices(text, slices));
      setDraft("");
      setSlices([]);
      stuckToEnd.current = true;
    } catch (error: unknown) {
      setProblem(error instanceof Error ? error.message : String(error));
    } finally {
      setSending(false);
    }
  };

  const stop = () => {
    if (link && conversation !== null) {
      void link.stopAssistant(conversation).catch(() => {});
    }
  };

  const name = AGENT_NAMES[choice.agent];
  const model = chosenModel(choice, lists[choice.agent]);
  const answering = transcript.answering;
  const hideKeys = mac ? "⌘I" : "Ctrl+I";
  const talking = transcript.exchanges.length > 0;
  const waitingOnYou = asking.some((call) => call.agent === name);

  return (
    <section
      id={ASSISTANT_PANEL_ID}
      data-testid="assistant"
      aria-label="Assistant"
      data-theme="dark"
      className="surface-dark flex h-full w-full flex-col text-[13px] leading-[1.55]"
      onKeyDown={(event) => {
        if (event.key === "Escape" && answering) {
          event.preventDefault();
          stop();
        }
      }}
    >
      <header className="flex h-14 shrink-0 items-center gap-2.5 pt-1 pr-2 pl-4">
        {/* The assistant's face: still while it waits, at work while it answers.
          The words beside it say the same for anyone who cannot see it move. */}
        <BotAvatar
          type="mech"
          size={28}
          theme="dark"
          state={answering ? "working" : "default"}
          aria-hidden
          data-testid="assistant-avatar"
          data-state={answering ? "working" : "default"}
        />
        <div className="flex min-w-0 flex-1 flex-col leading-tight">
          <h2
            aria-live="polite"
            data-testid="assistant-title"
            className={clsx(
              "truncate text-[13px] font-medium tracking-tighter text-zinc-900",
              answering && !waitingOnYou && "thinking-shimmer",
            )}
          >
            {waitingOnYou
              ? "Waiting for you"
              : answering
                ? "Working"
                : "Assistant"}
          </h2>
          <p className="truncate text-[11.5px] text-zinc-400">
            {model ? `${name} · ${model.name}` : name}
          </p>
        </div>
        <button
          type="button"
          tabIndex={0}
          aria-label="New conversation"
          title="New conversation"
          data-testid="assistant-new"
          onClick={forget}
          disabled={!talking && problem === null}
          className={ICON_BUTTON}
        >
          <PlusIcon className="size-4" />
        </button>
        <button
          type="button"
          tabIndex={0}
          aria-label="Hide the assistant"
          title={`Hide the assistant (${hideKeys})`}
          onClick={onHide}
          className={ICON_BUTTON}
        >
          <XIcon className="size-4" />
        </button>
      </header>

      <div
        ref={scroller}
        onScroll={(event) => {
          const element = event.currentTarget;
          stuckToEnd.current =
            element.scrollHeight - element.scrollTop - element.clientHeight <
            24;
        }}
        className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-4 pt-2 pb-4"
      >
        {!talking ? (
          <div className="flex flex-col gap-3">
            <p className="text-pretty text-zinc-500">
              Ask {name} about the source and the machine. It runs on this
              computer with the sign-in it already has, and works only through
              Disrupt’s tools, under the rules on Agents.
            </p>
            <ul className="flex flex-col items-start gap-1">
              {STARTERS.map((starter) => (
                <li key={starter}>
                  <button
                    type="button"
                    tabIndex={0}
                    disabled={!link || sending}
                    onClick={() => void send(starter)}
                    className={clsx(
                      "rounded-full px-3 py-1 text-left text-[12.5px] text-zinc-600 shadow-[0_0_0_1px_rgb(var(--ink,0_0_0)/0.07)] hover:bg-zinc-50 hover:text-zinc-900 disabled:opacity-40",
                      PRESS,
                      FOCUS,
                    )}
                  >
                    {starter}
                  </button>
                </li>
              ))}
            </ul>
          </div>
        ) : (
          <ol className="flex flex-col gap-6">
            {transcript.exchanges.map((exchange, index) => (
              <ExchangeView
                // biome-ignore lint/suspicious/noArrayIndexKey: exchanges are only ever added to the end
                key={index}
                exchange={exchange}
                name={name}
                asking={exchange.state === "answering" ? asking : NONE_ASKING}
                onDecide={onDecide}
                reduced={reduced}
              />
            ))}
          </ol>
        )}
        {transcript.ended !== null && transcript.ended !== "closed" && (
          <p
            data-testid="assistant-ended"
            className="mt-4 text-pretty text-zinc-500"
          >
            <InlineCode>{transcript.ended}</InlineCode>. Asking again starts a
            new conversation.
          </p>
        )}
      </div>

      <div className="shrink-0 px-3 pb-3">
        {problem !== null && (
          <p
            data-testid="assistant-problem"
            className="mb-2 px-1 text-pretty text-zinc-500"
          >
            <InlineCode>{problem}</InlineCode>
          </p>
        )}
        {/* The beam runs round the box while an answer comes, the one sign at the
          bottom of the panel that the assistant is at work. */}
        <BorderBeam
          size="md"
          colorVariant="ocean"
          theme="dark"
          strength={0.85}
          active={answering && !reduced}
          data-testid="assistant-beam"
          data-live={answering}
        >
          <div className="flex flex-col rounded-[22px] bg-white p-2 shadow-[0_0_0_1px_rgb(var(--ink,0_0_0)/0.1),0_1px_2px_rgb(var(--ink,0_0_0)/0.04)] has-focus-visible:shadow-[0_0_0_1px_rgb(var(--ink,0_0_0)/0.16),0_1px_2px_rgb(var(--ink,0_0_0)/0.04)]">
            {slices.length > 0 && (
              <ul
                aria-label="Slices to ask about"
                className="flex flex-wrap gap-1 px-1 pb-1"
              >
                {slices.map((slice) => (
                  <li key={`${slice.source}:${slice.t0Ns}:${slice.t1Ns}`}>
                    <SliceChip
                      slice={slice}
                      onRemove={() =>
                        setSlices((held) => held.filter((s) => s !== slice))
                      }
                    />
                  </li>
                ))}
              </ul>
            )}
            <textarea
              ref={box}
              data-testid="assistant-input"
              aria-label={`Ask ${name}`}
              aria-busy={answering}
              placeholder={
                slices.length > 0
                  ? `Ask ${name} about ${slices.length === 1 ? "this slice" : "these slices"}`
                  : talking
                    ? "Ask more"
                    : `Ask ${name} about the robot`
              }
              rows={2}
              value={draft}
              onChange={(event) => setDraft(event.target.value)}
              onKeyDown={(event) => {
                if (!isSendKey(event.nativeEvent)) return;
                event.preventDefault();
                if (!answering) void send();
              }}
              className="max-h-40 min-h-11 resize-none bg-transparent px-2 pt-1 text-pretty outline-none placeholder:text-zinc-400 [field-sizing:content]"
            />
            <div className="flex items-center gap-1">
              <span className="flex-1" />
              <ModelPicker
                choice={choice}
                lists={lists}
                talking={talking}
                onOpen={() => {
                  listModels("claude");
                  listModels("codex");
                }}
                onChoose={choose}
              />
              <button
                type="button"
                tabIndex={0}
                data-testid="assistant-send"
                aria-label={answering ? "Stop the answer" : "Send"}
                disabled={
                  !answering && (sending || draft.trim() === "" || !link)
                }
                onClick={() => (answering ? stop() : void send())}
                title={answering ? "Stop the answer (Esc)" : "Send (Return)"}
                className={clsx(
                  "relative grid size-8 shrink-0 place-items-center rounded-full transition-[background-color,opacity] duration-150 after:absolute after:-inset-1 disabled:opacity-30",
                  PRESS,
                  FOCUS,
                  answering
                    ? "bg-zinc-100 text-zinc-900 hover:bg-zinc-200"
                    : "bg-zinc-900 text-white hover:bg-zinc-700",
                )}
              >
                {answering ? (
                  <StopIcon className="size-3.5" />
                ) : (
                  <ArrowUp1Icon className="size-4" />
                )}
              </button>
            </div>
          </div>
        </BorderBeam>
      </div>
    </section>
  );
}

const NONE_ASKING: readonly AgentCall[] = [];

/**
 * A slice waiting in the prompt box, or sent with a question: its length, its source
 * and its ends, exact, as the measurement wrote them.
 */
function SliceChip({
  slice,
  onRemove,
}: {
  slice: SaidSlice;
  /** Absent once sent. */
  onRemove?: () => void;
}) {
  return (
    <span
      data-testid="assistant-slice"
      title={`${slice.from} to ${slice.to} on ${slice.source}`}
      className="inline-flex h-7 max-w-full items-center gap-1.5 rounded-full bg-zinc-100 pr-1 pl-2.5 text-xs text-zinc-600"
    >
      <SliceLength duration={slice.duration} />
      <span className="truncate">{slice.source}</span>
      <span className={`shrink-0 text-zinc-400 ${NUMBER}`}>{slice.from}</span>
      {onRemove ? (
        <button
          type="button"
          aria-label={`Take back the slice from ${slice.from}`}
          onClick={onRemove}
          className={`relative grid size-5 shrink-0 place-items-center rounded-full text-zinc-400 after:absolute after:-inset-1.5 hover:bg-zinc-200 hover:text-zinc-700 ${FOCUS}`}
        >
          <XIcon className="size-3" />
        </button>
      ) : (
        <span className="w-1" />
      )}
    </span>
  );
}

/** A slice's length: the number in mono, its unit a word in the text face. */
function SliceLength({ duration }: { duration: string }) {
  const unitAt = duration.lastIndexOf(" ");
  const number = unitAt < 0 ? duration : duration.slice(0, unitAt);
  const unit = unitAt < 0 ? "" : duration.slice(unitAt);
  return (
    <span className="shrink-0 text-zinc-900">
      <span className={NUMBER}>{number}</span>
      {unit}
    </span>
  );
}

/** What the person said: any slices sent with it, then their words. */
function SaidView({ said }: { said: string }) {
  const { slices, question } = useMemo(() => splitSaid(said), [said]);
  return (
    <div className="flex max-w-[85%] flex-col items-end gap-1 self-end">
      {slices.length > 0 && (
        <ul
          aria-label="Slices asked about"
          className="flex flex-wrap justify-end gap-1"
        >
          {slices.map((slice) => (
            <li key={`${slice.source}:${slice.from}:${slice.to}`}>
              <SliceChip slice={slice} />
            </li>
          ))}
        </ul>
      )}
      <p
        data-testid="assistant-said"
        className="rounded-2xl bg-zinc-100 px-3 py-1.5 text-pretty whitespace-pre-wrap"
      >
        {question}
      </p>
    </div>
  );
}

/** What the person said, and the answer as it came: thoughts, words and tool calls. */
const ExchangeView = memo(function ExchangeView({
  exchange,
  name,
  asking,
  onDecide,
  reduced,
}: {
  exchange: Exchange;
  name: string;
  asking: readonly AgentCall[];
  onDecide: (call: number, allow: boolean) => void;
  reduced: boolean;
}) {
  const live = exchange.state === "answering";
  const last = exchange.parts.at(-1);
  return (
    <li className="flex flex-col gap-2.5">
      <SaidView said={exchange.said} />
      {exchange.parts.map((part, index) => {
        const tail = live && index === exchange.parts.length - 1;
        if (part.kind === "text") {
          return (
            <AnswerText
              // biome-ignore lint/suspicious/noArrayIndexKey: parts are only ever added to the end
              key={index}
              text={part.text}
              live={tail}
              reduced={reduced}
            />
          );
        }
        if (part.kind === "thinking") {
          // biome-ignore lint/suspicious/noArrayIndexKey: as above
          return <Thoughts key={index} part={part} />;
        }
        return (
          <ToolCard
            key={`tool-${part.call}`}
            part={part}
            asking={askingFor(part, name, asking)}
            onDecide={onDecide}
          />
        );
      })}
      {/* The model is at work before anything has come and after a tool answered;
        a tool still running says so on its own line. */}
      {live &&
        (last === undefined ||
          (last.kind === "tool" && last.done !== null)) && (
          <ThinkingLine label={`${name} is thinking`} />
        )}
      {exchange.state === "stopped" && (
        <p className="text-zinc-400">Stopped.</p>
      )}
      {exchange.state === "failed" && exchange.error !== null && (
        <p data-testid="assistant-failed" className="text-pretty text-zinc-500">
          <InlineCode>{exchange.error}</InlineCode>
        </p>
      )}
      {exchange.state === "done" && <CopyAnswer exchange={exchange} />}
    </li>
  );
});

/**
 * Words of the answer, read as Markdown. While they come they are revealed at a
 * steady pace rather than in the bursts the program sends them in, and end in a caret
 * so an answer that pauses is never read as one that stopped.
 */
function AnswerText({
  text,
  live,
  reduced,
}: {
  text: string;
  live: boolean;
  reduced: boolean;
}) {
  const [shown, setShown] = useState(live ? 0 : text.length);
  const pacing = live && !reduced;
  const length = pacing ? Math.min(shown, text.length) : text.length;

  // Restarts as more words come; `shown` is where it had got to.
  // biome-ignore lint/correctness/useExhaustiveDependencies: see above
  useEffect(() => {
    if (!pacing || shown >= text.length) return;
    let frame = 0;
    let then = performance.now();
    let at = shown;
    const step = (now: number) => {
      at = revealNext(at, text.length, now - then);
      then = now;
      setShown(at);
      if (at < text.length) frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [pacing, text]);

  const visible = text.slice(0, length);
  const blocks = useMemo(() => parseMarkdown(visible, live), [visible, live]);
  return (
    <div data-testid="assistant-answer" data-live={live}>
      <MarkdownView blocks={blocks} tail={live ? <Caret /> : undefined} />
    </div>
  );
}

/** What the assistant thought: one line while it thinks, opened on request. */
function Thoughts({ part }: { part: ThinkingPart }) {
  const [open, setOpen] = useState(false);
  const lines = part.text.trim();
  return (
    <div data-testid="assistant-thinking-part" className="text-[12.5px]">
      <button
        type="button"
        tabIndex={0}
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className={clsx(
          "group flex h-5 items-center gap-1.5 rounded-lg text-zinc-400 hover:text-zinc-600",
          FOCUS,
        )}
      >
        {!part.over && <Orb state="breathing" />}
        <span className={clsx(!part.over && "thinking-shimmer")}>
          {part.over ? "Thought" : "Thinking"}
        </span>
        <ArrowRight2Icon
          className={clsx(
            "size-3 transition-transform duration-150",
            open && "rotate-90",
          )}
        />
      </button>
      {open && (
        <p className="mt-1 pl-3 text-pretty whitespace-pre-wrap text-zinc-500 shadow-[inset_2px_0_0_var(--color-zinc-100)]">
          {lines}
        </p>
      )}
    </div>
  );
}

/** Copies an answer's words, without its tool calls, to paste into a terminal. */
function CopyAnswer({ exchange }: { exchange: Exchange }) {
  const [copied, setCopied] = useState(false);
  const words = exchange.parts
    .flatMap((part) => (part.kind === "text" ? [part.text.trim()] : []))
    .join("\n\n");
  if (words === "") return null;
  return (
    <button
      type="button"
      tabIndex={0}
      data-testid="assistant-copy"
      aria-label={copied ? "Copied" : "Copy the answer"}
      title={copied ? "Copied" : "Copy the answer"}
      onClick={() => {
        void navigator.clipboard?.writeText(words).then(() => {
          setCopied(true);
          setTimeout(() => setCopied(false), 1200);
        });
      }}
      className={clsx(ICON_BUTTON, "-ml-1.5 size-6")}
    >
      {copied ? (
        <CheckIcon className="size-3.5" />
      ) : (
        <CopyIcon className="size-3.5" />
      )}
    </button>
  );
}

/** The cursor at the end of words still being written. */
function Caret() {
  return (
    <span
      aria-hidden
      data-testid="assistant-caret"
      className="ask-caret ml-0.5 inline-block h-[0.95em] w-[2px] translate-y-[2px] rounded-[1px] bg-zinc-900"
    />
  );
}

/**
 * An orb and a shimmering word while the assistant reads and has written nothing new
 * yet: before its first word, and after a tool answered.
 */
function ThinkingLine({ label }: { label: string }) {
  return (
    <output
      aria-label={label}
      data-testid="assistant-thinking"
      className="flex h-5 items-center gap-1.5 text-[12.5px]"
    >
      <Orb state="breathing" />
      <span className="thinking-shimmer">Thinking</span>
    </output>
  );
}
