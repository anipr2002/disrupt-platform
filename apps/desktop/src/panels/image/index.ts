import { imageHooks } from "../hooks";
import { definePanel } from "../registry";
import type { Setting } from "../settings";
import { DEFAULT_IMAGE, type ImageConfig, PICTURE_SCHEMAS } from "./image";

export type { ImageConfig } from "./image";

/**
 * A camera's latest picture, decoded and scaled in Rust to the size the panel shows
 * it; or its compressed video (H.264, H.265, VP9, AV1), decoded by the window's own
 * video decoder through WebCodecs. Annotations and calibration are not shown yet.
 */
export default definePanel<ImageConfig>({
  type: "Image",
  title: "Image",
  words: "A camera's pictures, raw or compressed",
  sources: ["bridge", "rosbridge", "file"],
  defaultConfig: DEFAULT_IMAGE,
  settings: (config) => {
    const colormap = config.imageMode?.colorMode === "colormap";
    const colours: Setting[] = [
      {
        input: "select",
        key: ["imageMode", "colorMode"],
        label: "Colour mode",
        fallback: "gradient",
        options: [
          { value: "gradient", label: "Gradient" },
          { value: "colormap", label: "Colour map" },
        ],
      },
      colormap
        ? {
            input: "select",
            key: ["imageMode", "colorMap"],
            label: "Colour map",
            fallback: "turbo",
            options: [
              { value: "turbo", label: "Turbo" },
              { value: "rainbow", label: "Rainbow" },
            ],
          }
        : {
            input: "gradient",
            key: ["imageMode", "gradient"],
            label: "Gradient",
          },
      {
        input: "number",
        key: ["imageMode", "minValue"],
        label: "Lowest value",
        placeholder: "0",
      },
      {
        input: "number",
        key: ["imageMode", "maxValue"],
        label: "Highest value",
        placeholder: "The encoding's",
        help: "255 for mono8, 10,000 for mono16 and 16UC1, 1 for 32FC1 when left empty.",
      },
    ];
    return [
      {
        input: "topic",
        key: ["imageMode", "imageTopic"],
        label: "Topic",
        schemas: PICTURE_SCHEMAS,
      },
      // Only for a camera chosen, and folded: most pictures have three channels.
      ...(config.imageMode?.imageTopic
        ? [
            {
              input: "group" as const,
              label: "Pictures of one channel",
              children: colours,
              collapsed: true,
            },
          ]
        : []),
      {
        input: "group",
        label: "View",
        children: [
          {
            input: "select",
            key: ["imageMode", "rotation"],
            label: "Rotation",
            fallback: 0,
            options: [
              { value: 0, label: "0°" },
              { value: 90, label: "90°" },
              { value: 180, label: "180°" },
              { value: 270, label: "270°" },
            ],
          },
          {
            input: "toggle",
            key: ["imageMode", "flipHorizontal"],
            label: "Flip horizontally",
          },
          {
            input: "toggle",
            key: ["imageMode", "flipVertical"],
            label: "Flip vertically",
          },
        ],
      },
      {
        input: "toggle",
        key: "smooth",
        label: "Smooth when enlarged",
        help: "Off shows each pixel of a small picture as a square.",
      },
    ];
  },
  ...imageHooks,
  load: () => import("./image-panel"),
});
