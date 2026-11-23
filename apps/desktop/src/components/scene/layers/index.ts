/**
 * Every layer the scene draws, in the order they are listed under it. To add one,
 * put it in a file of its own in this folder and add it here: this list is the only
 * place the scene learns of it. See `../layer.ts` for what a layer is given.
 */

import type { SceneLayer } from "../layer";
import { cameraViews } from "./camera-views";
import { drawn } from "./drawn";
import { drivenPaths } from "./driven-paths";
import { plannedMotion } from "./planned-motion";
import { pointClouds } from "./point-clouds";
import { reportedObstacles } from "./reported-obstacles";
import { segments } from "./segments";

export const SCENE_LAYERS: SceneLayer[] = [
  reportedObstacles,
  pointClouds,
  cameraViews,
  segments,
  plannedMotion,
  drawn,
  drivenPaths,
];
