"use client";

import { useEffect, useState } from "react";
import {
  type BoxFrame,
  type DriveInfo,
  parseBoxes,
  parseLidar,
  type Sweep,
} from "~/lib/drive";

/** The drive, read once for the whole page. */
export interface Drive {
  info: DriveInfo;
  sweeps: Sweep[];
  sweepTimes: Float64Array;
  boxes: BoxFrame[];
  boxTimes: Float64Array;
}

export const ARGO = "/argo";

let loading: Promise<Drive> | null = null;

/** Fetches the drive's files the first time something asks, and keeps them. */
export function loadDrive(): Promise<Drive> {
  if (!loading) {
    loading = Promise.all([
      fetch(`${ARGO}/drive.json`).then((r) => r.json() as Promise<DriveInfo>),
      fetch(`${ARGO}/lidar.bin`).then((r) => r.arrayBuffer()),
      fetch(`${ARGO}/boxes.bin`).then((r) => r.arrayBuffer()),
    ]).then(([info, lidar, boxes]) => {
      const sweeps = parseLidar(lidar);
      const frames = parseBoxes(boxes);
      return {
        info,
        sweeps,
        sweepTimes: Float64Array.from(sweeps, (s) => s.t),
        boxes: frames,
        boxTimes: Float64Array.from(frames, (f) => f.t),
      };
    });
    loading.catch(() => {
      loading = null;
    });
  }
  return loading;
}

/** The drive, once it is loaded and `wanted` has been true; null until then. */
export function useDrive(wanted = true): Drive | null {
  const [drive, setDrive] = useState<Drive | null>(null);
  useEffect(() => {
    if (!wanted || drive) return;
    let live = true;
    loadDrive()
      .then((d) => {
        if (live) setDrive(d);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [wanted, drive]);
  return drive;
}

/** Seconds into the recording when the first camera picture was taken. */
export const FIRST_PICTURE = 0.492;
/** The recording's length, as the page loops it. */
export const LENGTH = 15.94;
