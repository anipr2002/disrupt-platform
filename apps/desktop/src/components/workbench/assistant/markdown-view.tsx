"use client";

import { clsx } from "clsx";
import { Fragment, type ReactNode, useState } from "react";
import type { Align, Block, Inline } from "@/lib/workbench/markdown";
import { CheckIcon } from "../../icons/bulk/check";
import { CopyIcon } from "../../icons/bulk/copy";
import { INLINE_CODE } from "../../ui/inline-code";
import { ICON_BUTTON, NUMBER } from "../../ui/styles";

/**
 * An answer's blocks as read by `parseMarkdown`, in the panel's quiet type: headings a
 * step up in weight rather than size, tables with hairlines and right-aligned figures,
 * code in Geist Mono with a button to copy it. `tail` puts the writing caret after the
 * last words, wherever they end.
 */
export function MarkdownView({
  blocks,
  tail,
}: {
  blocks: Block[];
  tail?: ReactNode;
}) {
  return (
    <div className="flex flex-col gap-2.5">
      {blocks.map((block, index) => (
        <BlockView
          // biome-ignore lint/suspicious/noArrayIndexKey: blocks of an answer are only added to the end
          key={index}
          block={block}
          tail={index === blocks.length - 1 ? tail : undefined}
        />
      ))}
      {blocks.length === 0 && tail}
    </div>
  );
}

function BlockView({ block, tail }: { block: Block; tail?: ReactNode }) {
  switch (block.kind) {
    case "paragraph":
      return (
        <p className="text-pretty">
          <Inlines inlines={block.inlines} />
          {tail}
        </p>
      );
    case "heading":
      return (
        <p
          className={clsx(
            "text-balance tracking-tighter text-zinc-900",
            block.level <= 2 ? "mt-1 font-semibold" : "font-medium",
          )}
        >
          <Inlines inlines={block.inlines} />
          {tail}
        </p>
      );
    case "list": {
      const List = block.ordered ? "ol" : "ul";
      return (
        <List
          start={block.ordered && block.start !== 1 ? block.start : undefined}
          className={clsx(
            "flex flex-col gap-1 pl-5 marker:text-zinc-400",
            block.ordered ? "list-decimal marker:font-mono" : "list-disc",
          )}
        >
          {block.items.map((item, index) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: items are only added to the end
            <li key={index} className="pl-0.5">
              <MarkdownView
                blocks={item}
                tail={index === block.items.length - 1 ? tail : undefined}
              />
            </li>
          ))}
        </List>
      );
    }
    case "code":
      return <CodeBlock text={block.text} lang={block.lang} tail={tail} />;
    case "table":
      return (
        <div className="-mx-1 overflow-x-auto px-1">
          <table className="w-full border-collapse text-[12.5px]">
            <thead>
              <tr>
                {block.head.map((cell, column) => (
                  <th
                    // biome-ignore lint/suspicious/noArrayIndexKey: columns never move
                    key={column}
                    className={clsx(
                      "py-1 pr-3 text-left font-normal whitespace-nowrap text-zinc-400 last:pr-0",
                      alignClass(block.align[column]),
                    )}
                  >
                    <Inlines inlines={cell} />
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {block.rows.map((row, index) => (
                <tr
                  // biome-ignore lint/suspicious/noArrayIndexKey: rows are only added to the end
                  key={index}
                  className="shadow-[inset_0_1px_0_rgb(var(--ink,0_0_0)/0.06)]"
                >
                  {row.map((cell, column) => (
                    <td
                      // biome-ignore lint/suspicious/noArrayIndexKey: columns never move
                      key={column}
                      className={clsx(
                        "py-1 pr-3 align-top text-zinc-900 last:pr-0",
                        block.align[column] === "right" &&
                          `${NUMBER} tabular-nums`,
                        alignClass(block.align[column]),
                      )}
                    >
                      <Inlines inlines={cell} />
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
          {tail}
        </div>
      );
    case "quote":
      return (
        <div className="pl-3 text-zinc-500 shadow-[inset_2px_0_0_var(--color-zinc-200)]">
          <MarkdownView blocks={block.blocks} tail={tail} />
        </div>
      );
    case "rule":
      return <hr className="my-1 border-0 border-t border-zinc-100" />;
  }
}

function alignClass(align: Align | undefined) {
  if (align === "right") return "text-right";
  if (align === "center") return "text-center";
  return "";
}

/** A block of code, scrolling sideways rather than wrapping, with a copy button. */
function CodeBlock({
  text,
  lang,
  tail,
}: {
  text: string;
  lang: string;
  tail?: ReactNode;
}) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="group relative rounded-xl bg-zinc-50 shadow-[0_0_0_1px_rgb(var(--ink,0_0_0)/0.05)]">
      <div className="flex h-7 items-center pr-1 pl-3 text-[11.5px] text-zinc-400">
        <span className="flex-1">{lang}</span>
        <button
          type="button"
          tabIndex={0}
          aria-label={copied ? "Copied" : "Copy the code"}
          title={copied ? "Copied" : "Copy the code"}
          onClick={() => {
            void navigator.clipboard?.writeText(text).then(() => {
              setCopied(true);
              setTimeout(() => setCopied(false), 1200);
            });
          }}
          className={clsx(ICON_BUTTON, "size-6")}
        >
          {copied ? (
            <CheckIcon className="size-3.5" />
          ) : (
            <CopyIcon className="size-3.5" />
          )}
        </button>
      </div>
      <pre
        className={`overflow-x-auto px-3 pb-2.5 text-[11.5px] leading-[1.6] text-zinc-800 ${NUMBER}`}
      >
        <code>{text}</code>
        {tail}
      </pre>
    </div>
  );
}

/** The marks inside a block. */
export function Inlines({ inlines }: { inlines: Inline[] }) {
  return inlines.map((part, index) => {
    switch (part.kind) {
      case "text":
        // biome-ignore lint/suspicious/noArrayIndexKey: inlines of a block never move
        return <Fragment key={index}>{part.text}</Fragment>;
      case "code":
        return (
          // biome-ignore lint/suspicious/noArrayIndexKey: as above
          <code key={index} className={INLINE_CODE}>
            {part.text}
          </code>
        );
      case "strong":
        return (
          // biome-ignore lint/suspicious/noArrayIndexKey: as above
          <strong key={index} className="font-semibold text-zinc-900">
            <Inlines inlines={part.children} />
          </strong>
        );
      case "em":
        return (
          // biome-ignore lint/suspicious/noArrayIndexKey: as above
          <em key={index}>
            <Inlines inlines={part.children} />
          </em>
        );
      case "link":
        // Shown, not followed: the app's window would leave the app for the page.
        return (
          <span
            // biome-ignore lint/suspicious/noArrayIndexKey: as above
            key={index}
            title={part.href}
            className="underline decoration-zinc-300 underline-offset-2"
          >
            <Inlines inlines={part.children} />
          </span>
        );
    }
    return null;
  });
}
