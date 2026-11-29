"use client";

import { Fragment, type ReactNode, useMemo } from "react";
import type { PanelProps } from "../context";
import type { MarkdownConfig } from ".";
import { type Block, type Inline, readMarkdown } from "./markdown";

/** A Markdown panel: its text, drawn as elements, never as HTML. */
export default function MarkdownPanel({ context }: PanelProps<MarkdownConfig>) {
  const { markdown, fontSize } = context.config;
  const blocks = useMemo(() => readMarkdown(markdown ?? ""), [markdown]);
  if (blocks.length === 0) {
    return (
      <p
        data-testid="markdown-empty"
        className="px-3 py-2 text-[13px] text-zinc-500"
      >
        No text yet. Write it in this panel's settings (,).
      </p>
    );
  }
  return (
    <div
      data-testid="markdown"
      className="size-full overflow-y-auto px-4 py-3 text-zinc-800"
      style={{
        fontSize:
          typeof fontSize === "number" && Number.isFinite(fontSize)
            ? `${fontSize}px`
            : undefined,
      }}
    >
      <div className="flex max-w-prose flex-col gap-2 text-[1em] leading-relaxed text-pretty">
        {blocks.map((block, i) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: blocks have no identity but their place
          <Fragment key={i}>{drawBlock(block)}</Fragment>
        ))}
      </div>
    </div>
  );
}

const HEADING_SIZES = ["1.5em", "1.25em", "1.1em", "1em", "1em", "1em"];

function drawBlock(block: Block): ReactNode {
  switch (block.kind) {
    case "heading": {
      const Tag = `h${block.level}` as "h1";
      return (
        <Tag
          className="font-semibold tracking-tighter text-zinc-900"
          style={{ fontSize: HEADING_SIZES[block.level - 1] }}
        >
          {drawInline(block.children)}
        </Tag>
      );
    }
    case "paragraph":
      return <p>{drawInline(block.children)}</p>;
    case "list": {
      const Tag = block.ordered ? "ol" : "ul";
      return (
        <Tag
          start={block.ordered ? block.start : undefined}
          className={`flex flex-col gap-0.5 pl-5 ${block.ordered ? "list-decimal" : "list-disc"}`}
        >
          {block.items.map((item, i) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: as above
            <li key={i}>{drawInline(item)}</li>
          ))}
        </Tag>
      );
    }
    case "code":
      return (
        <pre className="overflow-x-auto rounded-lg bg-zinc-50 px-3 py-2 font-mono text-[0.9em] tracking-normal">
          <code>{block.text}</code>
        </pre>
      );
    case "quote":
      return (
        <blockquote className="border-l-2 border-zinc-200 pl-3 text-zinc-600">
          {drawInline(block.children)}
        </blockquote>
      );
    case "rule":
      return <hr className="my-1 border-zinc-100" />;
  }
}

function drawInline(runs: Inline[]): ReactNode {
  return runs.map(drawRun);
}

/** One run of a line; its key is its place, since runs have no identity but that. */
function drawRun(run: Inline, i: number): ReactNode {
  switch (run.kind) {
    case "text":
      return <Fragment key={i}>{run.text}</Fragment>;
    case "code":
      return (
        <code
          key={i}
          className="rounded bg-zinc-100 px-1 font-mono text-[0.9em] tracking-normal"
        >
          {run.text}
        </code>
      );
    case "strong":
      return (
        <strong key={i} className="font-semibold text-zinc-900">
          {drawInline(run.children)}
        </strong>
      );
    case "em":
      return <em key={i}>{drawInline(run.children)}</em>;
    case "link":
      return (
        <a
          key={i}
          href={run.href}
          target="_blank"
          rel="noreferrer noopener"
          className="text-zinc-900 underline decoration-zinc-300 underline-offset-2 hover:decoration-zinc-600"
        >
          {drawInline(run.children)}
        </a>
      );
  }
}
