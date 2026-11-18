"use client";

import { useEffect, useState } from "react";
import type { DataLink } from "@/lib/datalink/client";

/**
 * How many parts have a frame in the frame system a recording kept, asked once when
 * the recording is opened, so its Scene page is offered only when there is a scene.
 * Zero until it has answered, and for a recording that kept none.
 */
export function useRecordedFrames(link: DataLink | null): number {
  const [frames, setFrames] = useState<{
    link: DataLink;
    count: number;
  } | null>(null);
  useEffect(() => {
    if (!link) return;
    let current = true;
    link
      .frameSystem()
      .then((reply) => {
        if (current)
          setFrames({ link, count: reply.system?.frames.length ?? 0 });
      })
      .catch(() => {
        // A recording that cannot say has no scene to offer.
        if (current) setFrames({ link, count: 0 });
      });
    return () => {
      current = false;
    };
  }, [link]);
  return frames?.link === link ? frames.count : 0;
}
