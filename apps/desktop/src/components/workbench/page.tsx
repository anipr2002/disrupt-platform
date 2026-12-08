import type { ReactNode } from "react";

/**
 * One of the app's areas, such as the machines or the agents: a title, a line saying
 * where things stand, and the area's contents in a column of reading width.
 */
export function Page({
  title,
  description,
  action,
  lead,
  children,
}: {
  title: string;
  /** Above the title, for the one page that opens with the app's name. */
  lead?: ReactNode;
  /** A line under the title; given its own test id by whoever passes it. */
  description?: ReactNode;
  /** The area's main action, level with the title on its right. */
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="min-h-0 flex-1 overflow-y-auto">
      <div className="mx-auto max-w-2xl px-6 pt-6 pb-16 text-[13px] text-zinc-900">
        {lead}
        <div className="flex items-center justify-between gap-4">
          <h1 className="text-balance text-xl font-semibold tracking-tighter">
            {title}
          </h1>
          {action}
        </div>
        {description && (
          <div className="mt-1 text-pretty text-zinc-500">{description}</div>
        )}
        {children}
      </div>
    </div>
  );
}

/** The small grey heading over a part of a page. */
export function PartTitle({ children }: { children: ReactNode }) {
  return <h2 className="text-xs text-zinc-500">{children}</h2>;
}
