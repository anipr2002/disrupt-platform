import { audioHooks } from "../hooks";
import { definePanel } from "../registry";
import { AUDIO_SCHEMAS, type AudioConfig, DEFAULT_AUDIO } from "./audio";

export type { AudioConfig } from "./audio";

/**
 * Audio (`foxglove.RawAudio`: 16-bit PCM and G.711; `foxglove.CompressedAudio`: Opus,
 * AAC and G.726, decoded by the `audio` processor) heard in step with the moment shown,
 * and its waveform over a window. Keeping the pitch at other speeds is not done yet.
 */
export default definePanel<AudioConfig>({
  type: "Audio",
  title: "Audio",
  words: "A topic of sound, heard and drawn as its waveform",
  sources: ["bridge", "rosbridge", "file"],
  defaultConfig: DEFAULT_AUDIO,
  settings: () => [
    {
      input: "topic",
      key: "topic",
      label: "Topic",
      schemas: AUDIO_SCHEMAS,
    },
    { input: "colour", key: "color", label: "Colour" },
    {
      input: "number",
      key: "volume",
      label: "Volume",
      min: 0,
      max: 1,
      step: 0.05,
      placeholder: "1",
    },
    { input: "toggle", key: "mute", label: "Mute" },
    {
      input: "toggle",
      key: "preservePitch",
      label: "Preserve pitch",
      help: "Not done yet: at speeds other than 1× the sound changes pitch.",
    },
    {
      input: "number",
      key: "windowSize",
      label: "Window",
      unit: "s",
      min: 0.1,
      max: 60,
      step: 0.5,
      placeholder: "5",
    },
  ],
  ...audioHooks,
  load: () => import("./audio-panel"),
});
