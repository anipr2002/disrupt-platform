"use client";

import { clsx } from "clsx";
import { type ComponentType, type ReactNode, useEffect, useRef } from "react";
import type { RecordingStatus } from "@/lib/datalink/client";
import { connectedWords } from "@/lib/workbench/agents";
import { elapsedText } from "@/lib/workbench/recordings";
import { type Route, routeHash } from "@/lib/workbench/route";
import type { SidebarSection } from "@/lib/workbench/sidebar";
import {
  type SidebarChoice,
  type SidebarSize,
  sidebarAttribute,
  splitFailing,
  toggleMotion,
} from "@/lib/workbench/sidebar-size";
import { AiSquareSparkleIcon } from "../icons/bulk/ai-square-sparkle";
import { BarChartIcon } from "../icons/bulk/bar-chart";
import { BoxIcon } from "../icons/bulk/box";
import { CategoryIcon } from "../icons/bulk/category";
import { ChartActivityCircleNotificationIcon } from "../icons/bulk/chart-activity-circle-notification";
import { ClipboardIcon } from "../icons/bulk/clipboard";
import { Filter2Icon } from "../icons/bulk/filter-2";
import { GamingControllerIcon } from "../icons/bulk/gaming-controller";
import { GearSettingIcon } from "../icons/bulk/gear-setting";
import { Home2Icon } from "../icons/bulk/home-2";
import { Link1Icon } from "../icons/bulk/link-1";
import { RecordIcon } from "../icons/bulk/record";
import { SidebarCollapseIcon } from "../icons/sidebar-collapse";
import { BrandMark, Wordmark } from "../ui/brand-mark";
import type { PanelMotion } from "../ui/side-panel";
import { FOCUS, NUMBER } from "../ui/styles";
import { Tooltip, TooltipProvider } from "../ui/tooltip";

const ICONS: Record<Route, ComponentType<{ className?: string }>> = {
  machines: Home2Icon,
  timeline: BarChartIcon,
  dashboards: CategoryIcon,
  control: GamingControllerIcon,
  tuning: Filter2Icon,
  scene: BoxIcon,
  logs: ClipboardIcon,
  configure: GearSettingIcon,
  connect: Link1Icon,
  agents: AiSquareSparkleIcon,
  recordings: RecordIcon,
  live: ChartActivityCircleNotificationIcon,
};

/**
 * Words beside an icon. Collapsing, they go first and fast (100 ms, no delay), so the
 * rail narrows into space already empty; expanding, they wait for the width to arrive
 * (150 ms after 150 ms), so they never show in a box too small for them. Their width
 * snaps to nothing rather than moving: the row's `overflow-hidden` hides the rest.
 */
const WORDS =
  "collapsed:w-0 collapsed:opacity-0 morphing:transition-opacity morphing:delay-150 morphing:duration-150 morphing:ease-out-strong morphing:collapsed:delay-0 morphing:collapsed:duration-100";

/**
 * A mark that shows only collapsed, on the icon's corner, in for words that went: it
 * comes once the rail has narrowed and goes at once when it widens.
 */
const CORNER =
  "pointer-events-none absolute -top-0.5 -right-0.5 opacity-0 collapsed:opacity-100 morphing:transition-opacity morphing:duration-150 morphing:ease-out-strong morphing:collapsed:delay-150";

interface Props {
  sections: SidebarSection[];
  /** The place shown now, which the sidebar marks. */
  here: Route;
  /** How many agents are connected, for the dot beside Agents. */
  agents: number;
  /** Whether a recording is going, for the clock beside Recordings. */
  recording: RecordingStatus | null;
  /** `2 failing` beside the open machine's name, when viam-server says so. */
  failing?: string | null;
  /** What the person chose, or null to let the window's width decide. */
  choice?: SidebarChoice;
  /** How it is shown now, for the toggle's name and the tooltips. */
  size?: SidebarSize;
  /** How it last changed: it morphs only after a press with the pointer. */
  motion?: PanelMotion;
  /** Collapses or expands it. */
  onToggle?: (motion: PanelMotion) => void;
  /** Shown at the foot, below the places: the app's update, when one is ready. */
  footer?: ReactNode;
}

/**
 * The sidebar is the app's one dark surface: the brand's frame round every page, where
 * the wordmark's white letters and indigo outline read as they do on a sticker. Pages
 * and the data stay light. Words and icons on it are lightened to keep their contrast
 * (checked in `e2e/app.spec.ts`); nothing in it changes shape.
 */
export const SIDEBAR_SURFACE = "bg-zinc-950 text-zinc-300";

/** Whether a section is the open machine's, whose name may carry `failing`. */
const isMachineSection = (section: SidebarSection) =>
  section.entries.some((entry) => entry.route !== "live") &&
  section.title !== null;

/**
 * Down the left of the window, always: the home screen, the open machine's pages under
 * its name, and the app's areas. Each entry is a link to its place, so the keyboard,
 * the pointer and the browser's back button all work as they do anywhere.
 *
 * It collapses to its icons, each named in a tooltip, so the data has the room. Until
 * the person chooses, a window narrower than 1280 px collapses it (`sidebar-size.ts`).
 * The rail and its motion are the owner's saas-starter sidebar's: 213 px wide or 68,
 * which is the rail's padding, a row's padding and the icon's slot (17 + 8.5 + 17 +
 * 8.5 + 17), so every icon stays where it is and only the width moves.
 */
export function Sidebar({
  sections,
  here,
  agents,
  recording,
  failing = null,
  choice = null,
  size = "names",
  motion = "instant",
  onToggle,
  footer = null,
}: Props) {
  const collapsed = size === "icons";
  const toggleLabel = collapsed ? "Expand sidebar" : "Collapse sidebar";
  return (
    <TooltipProvider>
      <nav
        aria-label="Places"
        data-sidebar={sidebarAttribute(choice)}
        data-sidebar-motion={motion}
        data-surface="dark"
        className={clsx(
          "flex w-[213px] shrink-0 flex-col gap-[17px] overflow-hidden px-[17px] pt-3.5 pb-4 text-[13px] collapsed:w-[68px] morphing:transition-[width] morphing:duration-300 morphing:ease-out-strong",
          SIDEBAR_SURFACE,
        )}
      >
        {/* At the top, where nothing else in the window sits; the bottom-left corner is
          where Next's own badge is drawn while developing. The mark goes with the
          words when the rail collapses, leaving the toggle its room. */}
        <div className="flex h-6 w-full shrink-0 items-center justify-between">
          <div
            data-testid="brand"
            className={clsx(
              "group/brand flex shrink-0 items-center gap-1.5 overflow-hidden pl-[6.5px] collapsed:pl-0",
              WORDS,
            )}
          >
            <BrandMark />
            <Wordmark />
          </div>
          {onToggle && (
            <button
              type="button"
              tabIndex={0}
              onClick={(event) => onToggle(toggleMotion(event.detail))}
              aria-label={toggleLabel}
              aria-expanded={!collapsed}
              aria-keyshortcuts="["
              title={`${toggleLabel} ([)`}
              data-testid="sidebar-toggle"
              className={clsx(
                // Collapsed, the 5 px walks it back onto the line the icons sit on;
                // it glides there with the rail.
                "flex size-6 shrink-0 items-center justify-center rounded-[7px] text-zinc-400 transition-[background-color,color,scale] duration-150 ease-out-strong hover:bg-white/10 hover:text-white active:scale-95 active:bg-white/15 collapsed:mr-[5px] morphing:transition-[background-color,color,scale,margin] morphing:duration-300 motion-reduce:transition-none motion-reduce:active:scale-100",
                FOCUS,
              )}
            >
              <SidebarCollapseIcon
                data-testid="sidebar-toggle-icon"
                className="collapsed:rotate-180 morphing:transition-transform morphing:duration-300 morphing:ease-out-strong"
              />
            </button>
          )}
        </div>
        <div className="flex min-h-0 w-full flex-col gap-[19px] overflow-x-hidden overflow-y-auto [scrollbar-width:none]">
          {sections.map((section) => (
            <section
              key={section.title ?? section.entries[0]?.route}
              aria-label={section.title ?? undefined}
              className="flex w-full flex-col gap-2"
            >
              {section.title && (
                <Heading
                  title={section.title}
                  failing={
                    failing && isMachineSection(section) ? failing : null
                  }
                />
              )}
              <ul className="flex flex-col gap-1.5">
                {section.entries.map((entry) => (
                  <li key={entry.route}>
                    <Entry
                      route={entry.route}
                      title={entry.title}
                      here={entry.route === here}
                      agents={agents}
                      recording={recording}
                      collapsed={collapsed}
                    />
                  </li>
                ))}
              </ul>
            </section>
          ))}
        </div>
        {footer && <div className="mt-auto w-full">{footer}</div>}
      </nav>
    </TooltipProvider>
  );
}

/**
 * The open machine's name over its pages. Collapsed, the name fades without giving up
 * its height, so the rows below never shift up into its place; what is failing stays
 * as a count, in red.
 */
function Heading({
  title,
  failing,
}: {
  title: string;
  failing: string | null;
}) {
  const parts = failing ? splitFailing(failing) : null;
  return (
    <h2
      data-testid="sidebar-machine"
      title={title}
      className="flex h-4 items-center overflow-hidden px-[8.5px] text-xs whitespace-nowrap text-zinc-400"
    >
      <span
        className={clsx(
          "min-w-0 truncate collapsed:w-0 collapsed:opacity-0 morphing:transition-opacity morphing:duration-0 morphing:ease-out-strong morphing:collapsed:duration-100",
        )}
      >
        {title}
      </span>
      {parts && (
        <span
          data-testid="sidebar-failing"
          title={failing ?? undefined}
          className="ml-auto flex shrink-0 pl-2 text-red-400 collapsed:ml-0 collapsed:pl-0"
        >
          {parts.count}
          <span className={WORDS}>{parts.words}</span>
        </span>
      )}
    </h2>
  );
}

function Entry({
  route,
  title,
  here,
  agents,
  recording,
  collapsed,
}: {
  route: Route;
  title: string;
  here: boolean;
  agents: number;
  recording: RecordingStatus | null;
  collapsed: boolean;
}) {
  const Icon = ICONS[route];
  const named = route === "recordings" ? (recording?.named ?? null) : null;
  // The tests and the command palette find the areas by these names.
  const marks =
    route === "agents"
      ? {
          "data-testid": "agents",
          "data-connected": agents,
          title: collapsed ? undefined : connectedWords(agents),
        }
      : route === "recordings"
        ? {
            "data-testid": "recordings",
            "data-recording": named
              ? "named"
              : recording?.auto
                ? "auto"
                : "none",
          }
        : {};
  const dot = (route === "agents" && agents > 0) || named !== null;
  const link = (
    <a
      tabIndex={0}
      href={routeHash(route)}
      aria-current={here ? "page" : undefined}
      aria-label={named ? `${title}: recording ${named.name}` : undefined}
      {...marks}
      className={clsx(
        // The padding and the start alignment never change, so the icon's place never
        // does either: it lands centred only because the rail reaches 68 px.
        "flex h-[29px] w-full items-center justify-start gap-1.5 overflow-hidden rounded-[10px] px-[8.5px] whitespace-nowrap transition-[background-color,color,scale] duration-150 ease-out-strong active:scale-[0.985] motion-reduce:transition-none motion-reduce:active:scale-100",
        here
          ? "bg-white/10 font-medium text-white"
          : "text-zinc-400 hover:bg-white/5 hover:text-white active:bg-white/10",
        FOCUS,
      )}
    >
      <span className="relative flex size-[17px] shrink-0 items-center justify-center">
        <Icon
          className={clsx(
            "size-4 shrink-0",
            here ? "text-indigo-400" : "text-zinc-500",
          )}
        />
        {dot && (
          <span
            aria-hidden
            data-testid="sidebar-corner-dot"
            className={clsx(
              "size-1.5 rounded-full bg-indigo-400 ring-2 ring-zinc-950",
              CORNER,
            )}
          />
        )}
      </span>
      <span className={clsx("min-w-0 truncate", WORDS)}>{title}</span>
      {route === "agents" && agents > 0 && (
        <span
          aria-hidden
          className={clsx(
            "ml-auto size-1.5 shrink-0 rounded-full bg-indigo-400",
            WORDS,
          )}
        />
      )}
      {named && (
        <span
          className={clsx(
            "ml-auto flex shrink-0 items-center gap-1.5 overflow-hidden text-indigo-300",
            WORDS,
          )}
        >
          <span aria-hidden className="size-1.5 rounded-full bg-indigo-400" />
          <Clock startedNs={named.startedNs} />
        </span>
      )}
    </a>
  );
  const detail =
    route === "agents"
      ? connectedWords(agents)
      : named
        ? `recording ${named.name}`
        : null;
  return (
    <Tooltip
      disabled={!collapsed}
      trigger={link}
      content={
        <>
          {title}
          {detail && <span className="text-white/60"> · {detail}</span>}
        </>
      }
    />
  );
}

/**
 * How long a recording has run, written in place once a second rather than through
 * React, and padded so it never moves the words beside it.
 */
function Clock({ startedNs }: { startedNs: bigint }) {
  const ref = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const write = () => {
      if (ref.current) {
        ref.current.textContent = elapsedText(startedNs, Date.now());
      }
    };
    write();
    const timer = setInterval(write, 1000);
    return () => clearInterval(timer);
  }, [startedNs]);
  return (
    <span
      ref={ref}
      data-testid="recording-clock"
      className={clsx("text-xs", NUMBER)}
    />
  );
}
