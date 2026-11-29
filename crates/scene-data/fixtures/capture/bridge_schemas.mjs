// Checks the definitions `ros2.py` put together against those foxglove_bridge itself
// sends for the same topics, while `ros2.py … <seconds>` holds them advertised.
//
//   node bridge_schemas.mjs ws://127.0.0.1:18765 crates/scene-data/fixtures/ros2
//
// Prints each topic's name and whether the two agree byte for byte; exits 1 if any differ.
// map_msgs is built only in /tmp, where the bridge cannot find it, so grid_update is not
// advertised with a definition and is reported as missing.

import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const [url, folder] = process.argv.slice(2);
const names = readdirSync(folder).filter((name) => !name.includes("."));
const wanted = new Map(names.map((name) => [`/scene_fixture/${name}`, name]));
const seen = new Map();

const socket = new WebSocket(url, ["foxglove.sdk.v1", "foxglove.websocket.v1"]);
socket.onmessage = (event) => {
  if (typeof event.data !== "string") return;
  const message = JSON.parse(event.data);
  if (message.op !== "advertise") return;
  for (const channel of message.channels) {
    if (wanted.has(channel.topic)) seen.set(channel.topic, channel);
  }
};

setTimeout(() => {
  let differ = false;
  for (const [topic, name] of wanted) {
    const channel = seen.get(topic);
    if (!channel) {
      console.log(`${name}: not advertised`);
      continue;
    }
    const ours = readFileSync(join(folder, name, "schema"), "utf8");
    const same = ours === channel.schema;
    differ ||= !same;
    console.log(`${name}: ${channel.schemaName} ${same ? "same" : "DIFFERENT"}`);
  }
  socket.close();
  process.exit(differ ? 1 : 0);
}, 8000);
