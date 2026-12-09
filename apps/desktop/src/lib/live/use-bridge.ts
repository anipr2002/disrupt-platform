"use client";

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { DataLink } from "@/lib/datalink/client";
import type { BridgeStatus, SourceKind } from "./bridge";
import {
  LAUNCH_POLL_MS,
  type LaunchKind,
  type LaunchStatus,
  launching,
} from "./launch";
import { type Opening, openingName } from "./opening";
import type { PlatformAccountCalls, PlatformListing } from "./platform";
import {
  forgetBridge,
  parseRecentBridges,
  RECENT_BRIDGES_KEY,
  type RecentBridge,
  rememberBridge,
  seenBridge,
  serializeRecentBridges,
} from "./recent-bridges";

/** How often the engine is asked how the source stands. */
const ASK_EVERY_MS = 1000;

export interface BridgeControls {
  /** How the source stands; null until the engine has said. */
  status: BridgeStatus | null;
  /** The sources opened before, newest first. */
  recent: RecentBridge[];
  /** Connects to a Foxglove WebSocket server (the default) or rosbridge at `url`. */
  connect: (url: string, kind?: Exclude<SourceKind, "files">) => Promise<void>;
  /** Opens files on the engine's computer, or recordings at `http(s)://` URLs. */
  openFiles: (paths: string[]) => Promise<void>;
  /**
   * The recordings a data platform server keeps, newest first, with its devices; only
   * `deviceId`'s when given.
   */
  serverRecordings: (
    server: string,
    deviceId: string | null,
  ) => Promise<PlatformListing>;
  /** Opens a recording a data platform server keeps, read from it by range. */
  openFromServer: (server: string, recording: string) => Promise<void>;
  /** Signing in to a data platform server, through the engine. */
  serverAccount: PlatformAccountCalls;
  /**
   * The recording being opened, from the press until the loading screen says the page
   * has read it (`doneOpening`); null otherwise, and at once if opening fails.
   */
  opening: Opening | null;
  /** Says the page has read the recording just opened. */
  doneOpening: () => void;
  /** Asks again at once, as after a playback change. */
  refresh: () => void;
  disconnect: () => Promise<void>;
  forget: (url: string) => void;
  /** The bridge started from here, and every way each kind could be started. */
  launch: LaunchStatus | null;
  /**
   * Starts a bridge the way `way` names (in `distro`, for a new container); the engine
   * connects to it once it listens.
   */
  startHere: (kind: LaunchKind, way?: string, distro?: string) => Promise<void>;
  /** Asks Docker's contexts again, and what is installed here. */
  lookAgain: () => Promise<void>;
  /** Stops the bridge started on this computer. */
  stopHere: () => Promise<void>;
}

/**
 * The source the engine has open or is reaching, asked about every second, and the
 * sources opened before, kept in this window's local storage as machines are.
 */
export function useBridge(
  link: DataLink | null,
  fail: (message: string) => void,
): BridgeControls {
  const [status, setStatus] = useState<BridgeStatus | null>(null);
  const [recent, setRecent] = useState<RecentBridge[]>([]);
  const [launch, setLaunch] = useState<LaunchStatus | null>(null);
  const [opening, setOpening] = useState<Opening | null>(null);
  const askRef = useRef<() => void>(() => {});

  useEffect(() => {
    setRecent(parseRecentBridges(localStorage.getItem(RECENT_BRIDGES_KEY)));
  }, []);

  const keep = useCallback(
    (change: (list: RecentBridge[]) => RecentBridge[]) => {
      setRecent((list) => {
        const next = change(list);
        localStorage.setItem(RECENT_BRIDGES_KEY, serializeRecentBridges(next));
        return next;
      });
    },
    [],
  );

  useEffect(() => {
    if (!link) {
      setStatus(null);
      return;
    }
    let current = true;
    const ask = () => {
      link
        .source()
        .then((next) => {
          if (current) setStatus(next);
        })
        .catch(() => {
          // The link closing is said elsewhere; the next ask may answer.
        });
    };
    askRef.current = ask;
    ask();
    const timer = setInterval(ask, ASK_EVERY_MS);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [link]);

  // A source is remembered once connected, and again as what it offers changes.
  const remembered = useRef("");
  useEffect(() => {
    if (!status) return;
    const seen = seenBridge(status, Date.now());
    if (!seen) return;
    const said = `${seen.kind}\n${seen.url}\n${seen.topics}\n${seen.rosDistro ?? ""}`;
    if (said === remembered.current) return;
    remembered.current = said;
    keep((list) => rememberBridge(list, seen));
  }, [status, keep]);

  const connect = useCallback(
    async (url: string, kind: Exclude<SourceKind, "files"> = "foxglove") => {
      if (!link) return;
      setStatus(await link.sourceOpen(kind, { url }));
    },
    [link],
  );

  // Every recording opened goes through here, so the loading screen covers each the
  // same way: shown from the press, lifted at once if the engine cannot open it.
  const open = useCallback(
    async (name: string, paths: () => Promise<string[]>) => {
      if (!link) return;
      const started = performance.now();
      const mine = { name, startedMs: started, openedMs: null };
      setOpening(mine);
      try {
        setStatus(await link.sourceOpen("files", { paths: await paths() }));
        setOpening((current) =>
          current === mine ? { ...mine, openedMs: performance.now() } : current,
        );
      } catch (error) {
        setOpening((current) => (current === mine ? null : current));
        throw error;
      }
    },
    [link],
  );

  const openFiles = useCallback(
    (paths: string[]) => open(openingName(paths), async () => paths),
    [open],
  );

  const serverRecordings = useCallback(
    async (server: string, deviceId: string | null) => {
      if (!link) throw new Error("the data link is not open");
      return link.platformRecordings(server, deviceId);
    },
    [link],
  );

  const openFromServer = useCallback(
    (server: string, recording: string) =>
      open(recording, async () => {
        if (!link) throw new Error("the data link is not open");
        return [await link.platformLink(server, recording)];
      }),
    [open, link],
  );

  const serverAccount = useMemo<PlatformAccountCalls>(() => {
    const linked = () => {
      if (!link) throw new Error("the data link is not open");
      return link;
    };
    return {
      standing: async (server) => linked().platformAccount(server),
      signIn: async (server) => linked().platformSignIn(server),
      signOut: async (server) => linked().platformSignOut(server),
      openPage: async (server) => linked().platformOpenPage(server),
    };
  }, [link]);
  const doneOpening = useCallback(() => setOpening(null), []);

  const disconnect = useCallback(async () => {
    if (!link) return;
    try {
      setStatus(await link.sourceClose());
    } catch (error) {
      fail(error instanceof Error ? error.message : String(error));
    }
  }, [link, fail]);

  const forget = useCallback(
    (url: string) => keep((list) => forgetBridge(list, url)),
    [keep],
  );

  const refresh = useCallback(() => askRef.current(), []);

  // The bridge started here, asked about every second, and more often on its way up,
  // so the line under the form keeps up with what it prints.
  // Faster too while Docker's contexts are being asked, so what they say shows soon.
  const up = launching(launch) || (launch?.looking ?? false);
  useEffect(() => {
    if (!link) {
      setLaunch(null);
      return;
    }
    let current = true;
    const ask = () => {
      link
        .sourceLaunch()
        .then((next) => {
          if (current) setLaunch(next);
        })
        .catch(() => {
          // An engine from before bridges could be started here says nothing.
        });
    };
    ask();
    const timer = setInterval(ask, up ? LAUNCH_POLL_MS : ASK_EVERY_MS);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [link, up]);

  const startHere = useCallback(
    async (kind: LaunchKind, way?: string, distro?: string) => {
      if (!link) return;
      setLaunch(await link.sourceLaunchStart(kind, way, distro));
    },
    [link],
  );

  const lookAgain = useCallback(async () => {
    if (!link) return;
    setLaunch(await link.sourceLaunch(true));
  }, [link]);

  const stopHere = useCallback(async () => {
    if (!link) return;
    setLaunch(await link.sourceLaunchStop());
  }, [link]);

  return {
    status,
    recent,
    connect,
    openFiles,
    serverRecordings,
    openFromServer,
    serverAccount,
    opening,
    doneOpening,
    refresh,
    disconnect,
    forget,
    launch,
    startHere,
    lookAgain,
    stopHere,
  };
}
