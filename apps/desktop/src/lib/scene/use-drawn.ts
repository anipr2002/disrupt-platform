"use client";

import { useEffect, useState } from "react";
import type { DataLink } from "@/lib/datalink/client";

/** How often to ask whether a program has drawn something, while connected. */
const ASK_EVERY_MS = 1000;

/**
 * Whether programs have drawn anything in the Scene, asked once a second with the
 * revision last seen, so a machine whose configuration gives no part a frame is still
 * offered its Scene once a program draws in it. False with no link.
 */
export function useDrawnSomething(link: DataLink | null): boolean {
  const [drawn, setDrawn] = useState<{ link: DataLink; any: boolean } | null>(
    null,
  );
  useEffect(() => {
    if (!link) return;
    let current = true;
    let revision: number | undefined;
    const ask = () => {
      link
        .drawings(revision)
        .then((reply) => {
          if (!current) return;
          revision = reply.revision;
          const any = reply.count > 0;
          setDrawn((was) =>
            was?.link === link && was.any === any ? was : { link, any },
          );
        })
        .catch(() => {
          // Asked again in a second; a link that has gone is said elsewhere.
        });
    };
    ask();
    const every = setInterval(ask, ASK_EVERY_MS);
    return () => {
      current = false;
      clearInterval(every);
    };
  }, [link]);
  return drawn?.link === link ? drawn.any : false;
}
