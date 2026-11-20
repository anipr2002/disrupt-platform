"use client";

import { useEffect, useState } from "react";
import type { DataLink } from "@/lib/datalink/client";
import { sameSources } from "@/lib/workbench/camera";
import {
  type ListedServices,
  pictureServices,
  servicesFor,
} from "@/lib/workbench/vision";

/** How often the services are asked again: one may be added, or built late. */
const ASK_EVERY_MS = 5000;

/**
 * The vision services whose own camera is `camera` and that can show something over
 * its picture, by name, asked for while `live`
 * and again every few seconds, since viam-server may build a service a few seconds
 * after its camera. None for a recording played back.
 */
export function useVisionServices(
  link: DataLink,
  camera: string,
  live: boolean,
): string[] {
  const [listed, setListed] = useState<ListedServices | null>(null);
  useEffect(() => {
    setListed(null);
    if (!live) return;
    let on = true;
    const ask = () => {
      link
        .visionServices(camera)
        .then((found) => {
          if (!on) return;
          const names = pictureServices(found);
          setListed((before) =>
            before?.camera === camera && sameSources(before.names, names)
              ? before
              : { camera, names },
          );
        })
        // A machine that cannot be asked has none to offer; the camera says why.
        .catch(() => {});
    };
    ask();
    const timer = window.setInterval(ask, ASK_EVERY_MS);
    return () => {
      on = false;
      window.clearInterval(timer);
    };
  }, [link, camera, live]);
  return live ? servicesFor(listed, camera) : [];
}
