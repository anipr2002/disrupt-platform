"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import type { DataLink } from "@/lib/datalink/client";
import type { BridgeStatus } from "./bridge";
import {
  forgetBridge,
  parseRecentBridges,
  RECENT_BRIDGES_KEY,
  type RecentBridge,
  rememberBridge,
  seenBridge,
  serializeRecentBridges,
} from "./recent-bridges";

/** How often the engine is asked how the bridge stands. */
const ASK_EVERY_MS = 1000;

export interface BridgeControls {
  /** How the bridge stands; null until the engine has said. */
  status: BridgeStatus | null;
  /** The bridges connected to before, newest first. */
  recent: RecentBridge[];
  connect: (url: string) => Promise<void>;
  disconnect: () => Promise<void>;
  forget: (url: string) => void;
}

/**
 * The ROS bridge the engine is connected to or reaching, asked about every second, and
 * the bridges connected to before, kept in this window's local storage as machines are.
 */
export function useBridge(
  link: DataLink | null,
  fail: (message: string) => void,
): BridgeControls {
  const [status, setStatus] = useState<BridgeStatus | null>(null);
  const [recent, setRecent] = useState<RecentBridge[]>([]);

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
        .bridge()
        .then((next) => {
          if (current) setStatus(next);
        })
        .catch(() => {
          // The link closing is said elsewhere; the next ask may answer.
        });
    };
    ask();
    const timer = setInterval(ask, ASK_EVERY_MS);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [link]);

  // A bridge is remembered once connected, and again as what it offers changes.
  const remembered = useRef("");
  useEffect(() => {
    if (!status) return;
    const seen = seenBridge(status, Date.now());
    if (!seen) return;
    const said = `${seen.url}\n${seen.topics}\n${seen.rosDistro ?? ""}`;
    if (said === remembered.current) return;
    remembered.current = said;
    keep((list) => rememberBridge(list, seen));
  }, [status, keep]);

  const connect = useCallback(
    async (url: string) => {
      if (!link) return;
      setStatus(await link.bridgeConnect(url));
    },
    [link],
  );

  const disconnect = useCallback(async () => {
    if (!link) return;
    try {
      setStatus(await link.bridgeDisconnect());
    } catch (error) {
      fail(error instanceof Error ? error.message : String(error));
    }
  }, [link, fail]);

  const forget = useCallback(
    (url: string) => keep((list) => forgetBridge(list, url)),
    [keep],
  );

  return { status, recent, connect, disconnect, forget };
}
