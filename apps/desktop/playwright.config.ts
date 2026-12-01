import { defineConfig, devices } from "@playwright/test";
import { AGENT_SOCKET, FAKE_CLAUDE_MODELS } from "./e2e/agent-socket";
import {
  BUILD_RECORDINGS_FOLDER,
  BUILD_VERSIONS_FOLDER,
} from "./e2e/build-folder";
import { CALIBRATION_VERSIONS_FOLDER } from "./e2e/calibration-folder";
import { DASHBOARDS_FOLDER, DASHBOARDS_SOCKET } from "./e2e/dashboards-engine";
import { HOLD_FILE, HOLD_SOCKET } from "./e2e/hold-engine";
import { CONFIG_VERSIONS_FOLDER, MACHINES_FOLDER } from "./e2e/machines-folder";
import { MOTION_AGENT_SOCKET } from "./e2e/motion-socket";
import {
  AGENT_RECORDINGS_FOLDER,
  POINTS_RECORDINGS_FOLDER,
  RECORDINGS_FOLDER,
  SCENE_RECORDINGS_FOLDER,
} from "./e2e/recordings-folder";
import {
  REPLAY_DRAW_PORT,
  REPLAY_RECORDINGS,
  REPLAY_SOCKET,
} from "./e2e/replay-engine";
import { ROVER_RECORDINGS_FOLDER } from "./e2e/rover-folder";
import { SEGMENTS_RECORDINGS_FOLDER } from "./e2e/segments-folder";
import {
  NETWORK_DASHBOARDS_FOLDER,
  NETWORK_RECORDINGS_FOLDER,
  VIDEO_RECORDINGS_FOLDER,
} from "./e2e/video-folder";
import { VISION_RECORDINGS_FOLDER } from "./e2e/vision-folder";
import { VISUALS_RECORDINGS_FOLDER } from "./e2e/visuals-folder";

/**
 * End-to-end tests run the real UI in a browser against the real engine, with no
 * Tauri window. That works because sample data travels over a WebSocket rather than
 * Tauri's IPC, so the browser exercises the same data path as the desktop app.
 *
 * WebKit is the engine under test because Tauri uses WebKit on both macOS and Linux.
 */
/**
 * Where the UI's dev server listens. Other projects' dev servers on this computer may
 * hold the usual port, and one reused by mistake fails every test with a stranger's
 * page, so `DISRUPT_E2E_PORT` can pick another.
 */
const UI_PORT = Number(process.env.DISRUPT_E2E_PORT ?? 3100);

export default defineConfig({
  testDir: "./e2e",
  // A ROS bridge's specs need an engine of their own and the ROS containers, which only
  // `playwright.live.config.ts` (`pnpm test:live`) starts.
  testIgnore: ["live.spec.ts", "live-*.spec.ts"],
  timeout: 60_000,
  fullyParallel: true,
  reporter: [["list"]],
  use: {
    baseURL: `http://localhost:${UI_PORT}`,
    trace: "retain-on-failure",
    // Panels slide into place after a drop; the tests read where they landed at once.
    contextOptions: { reducedMotion: "reduce" },
  },
  projects: [
    {
      name: "webkit",
      // Two device pixels per CSS pixel, as on the high-density displays most people
      // use. The plot asks for one bucket per device pixel, so this is the harder case.
      use: { ...devices["Desktop Safari"], deviceScaleFactor: 2 },
    },
  ],
  webServer: [
    {
      // Fixed port 4780 and token "dev", matching the browser defaults in
      // src/lib/datalink/endpoint.ts.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // A simulated robot, for the tests that need mixed rates, steps and dropouts.
      // Pages reach it with `?port=4781&token=robot`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4781",
        DISRUPT_TOKEN: "robot",
        DISRUPT_PROFILE: "robot",
        DISRUPT_HISTORY_S: "120",
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // A real viam-server with fake components, for the tests that connect to a
      // machine. Needs viam-server installed; see AGENTS.md.
      command: "viam-server -config e2e/fixtures/fake-machine.json",
      port: 18080,
      timeout: 60_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // The same, but refusing anyone without its API key.
      command: "viam-server -config e2e/fixtures/fake-machine-with-key.json",
      port: 18081,
      timeout: 60_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of their own for the machine tests, which connect and disconnect:
      // the connection belongs to the engine, so sharing one would make tests collide.
      // It keeps the machines they make, and versions of the configurations it runs,
      // in folders made fresh for each run.
      // Pages reach it with `?port=4782&token=machine`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4782",
        DISRUPT_TOKEN: "machine",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_MACHINES: MACHINES_FOLDER,
        DISRUPT_CONFIG_VERSIONS: CONFIG_VERSIONS_FOLDER,
        // The viam-servers it runs start $SHELL for a shell on the machine: the plain
        // one, rather than whatever the person running the tests has set up.
        SHELL: "/bin/sh",
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of their own for the agent tests, serving agents on a socket, so
      // the rules they change and the moves they leave waiting reach no other test.
      // Pages reach it with `?port=4783&token=agents`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4783",
        DISRUPT_TOKEN: "agents",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_AGENT_SOCKET: AGENT_SOCKET,
        // Episodes agents mark are kept beside the recordings.
        DISRUPT_RECORDINGS: AGENT_RECORDINGS_FOLDER,
        // Programs that stand in for Claude Code and Codex, so the usage limits on
        // the Agents page are read without anyone's sign-in.
        DISRUPT_CLAUDE: "e2e/fixtures/fake-claude.sh",
        DISRUPT_CODEX: "e2e/fixtures/fake-codex.sh",
        DISRUPT_FAKE_CLAUDE_MODELS: FAKE_CLAUDE_MODELS,
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of their own for the Stop hold tests, serving agents on a socket of
      // its own and keeping the hold in a file of its own, so a hold they leave reaches
      // no other test. It runs its own fake machine on 18102.
      // Pages reach it with `?port=4789&token=hold`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4789",
        DISRUPT_TOKEN: "hold",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_AGENT_SOCKET: HOLD_SOCKET,
        DISRUPT_AGENT_HOLD: HOLD_FILE,
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of their own for the recording tests, recording into a folder made
      // fresh for each run, so what they record and keep reaches no other test.
      // Pages reach it with `?port=4784&token=recordings`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4784",
        DISRUPT_TOKEN: "recordings",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_RECORDINGS: RECORDINGS_FOLDER,
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of their own for the tuning tests, which run a machine with a
      // simulated motor (from modules/robot) on port 18088 and change its gains.
      // Pages reach it with `?port=4785&token=tuning`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4785",
        DISRUPT_TOKEN: "tuning",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of their own for the vision tests, which connect to the machine
      // below and record into a folder made fresh for each run.
      // Pages reach it with `?port=4788&token=vision`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4788",
        DISRUPT_TOKEN: "vision",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_RECORDINGS: VISION_RECORDINGS_FOLDER,
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // A viam-server whose vision services look at a fixed picture of a red square
      // and a blue bar, and the fake one, which labels any picture.
      command: "viam-server -config e2e/fixtures/vision-machine.json",
      port: 18096,
      timeout: 60_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of its own for the scene tests, which move the arm of the machine
      // they connect to, recording into a folder made fresh for each run.
      // Pages reach it with `?port=4786&token=scene`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4786",
        DISRUPT_TOKEN: "scene",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        // Its recordings, to play the scene back from.
        DISRUPT_RECORDINGS: SCENE_RECORDINGS_FOLDER,
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // A real viam-server with a fake arm that has a kinematic model, a gripper on
      // it, a camera and obstacles, each with a frame, for the scene tests.
      command: "viam-server -config e2e/fixtures/scene-machine.json",
      port: 18100,
      timeout: 60_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of its own for the Scene page's tests, which select, hide, measure
      // and propose poses on the machine they connect to, and take draw calls on
      // 13032, never the visualizer's 3030.
      // Pages reach it with `?port=4796&token=scene-page`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4796",
        DISRUPT_TOKEN: "scene-page",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_DRAW_PORT: "13032",
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of its own for the build mode tests, which change the configuration
      // of the machine it runs from a file on 18116, keep that file's versions and
      // record into folders made fresh for each run (`e2e/build-folder.ts`).
      // Pages reach it with `?port=4801&token=build`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4801",
        DISRUPT_TOKEN: "build",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_CONFIG_VERSIONS: BUILD_VERSIONS_FOLDER,
        DISRUPT_RECORDINGS: BUILD_RECORDINGS_FOLDER,
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // The scene tests' machine again, on a port of its own for the Scene page's
      // tests: a fake UR5e on a table, a gripper, a camera, a ball and a fake world
      // state store.
      command: "viam-server -config e2e/fixtures/scene-page-machine.json",
      port: 18111,
      timeout: 60_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of its own for the point cloud tests, whose cameras' clouds it
      // keeps and records into a folder made fresh for each run.
      // Pages reach it with `?port=4787&token=points`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4787",
        DISRUPT_TOKEN: "points",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_RECORDINGS: POINTS_RECORDINGS_FOLDER,
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // A real viam-server with viam-server's fake camera at its own size, with a
      // frame, and a small one with none, for the point cloud tests.
      command: "viam-server -config e2e/fixtures/points-machine.json",
      port: 18094,
      timeout: 60_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of its own for the motion tests, which move the arms of the machines
      // below and leave agents' moves waiting, serving agents on a socket of its own.
      // Pages reach it with `?port=4791&token=motion`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4791",
        DISRUPT_TOKEN: "motion",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_AGENT_SOCKET: MOTION_AGENT_SOCKET,
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of its own for the move mode tests, which drag, plan and run the arms
      // of a viam-server they start themselves on 18115, with Disrupt's module.
      // Pages reach it with `?port=4800&token=move`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4800",
        DISRUPT_TOKEN: "move",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // A real viam-server with a fake UR5e that has a frame, for planning its moves.
      command: "viam-server -config e2e/fixtures/motion-machine.json",
      port: 18104,
      timeout: 60_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // The same arm with a crate around its end where it starts, at zero.
      command: "viam-server -config e2e/fixtures/motion-crate-machine.json",
      port: 18105,
      timeout: 60_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of its own for the tests of what programs draw with Viam's
      // visualizer client, which it takes on port 13030, never the visualizer's 3030.
      // Pages reach it with `?port=4790&token=draw`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4790",
        DISRUPT_TOKEN: "draw",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_DRAW_PORT: "13030",
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // A real viam-server with a table placed by a turned frame, for the drawing
      // tests to draw in, and a sensor, so its plots have something to show.
      command: "viam-server -config e2e/fixtures/draw-machine.json",
      port: 18103,
      timeout: 60_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of its own for the tests of plans and drawings played back, which
      // record, plan and draw, recording into a folder made fresh for each run, serving
      // agents on a socket of its own and taking draw calls on 13031.
      // Pages reach it with `?port=4793&token=replay`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4793",
        DISRUPT_TOKEN: "replay",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_RECORDINGS: REPLAY_RECORDINGS,
        DISRUPT_AGENT_SOCKET: REPLAY_SOCKET,
        DISRUPT_DRAW_PORT: String(REPLAY_DRAW_PORT),
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of its own for the video tests, which connect to a viam-server with
      // Disrupt's clock cameras that they start on 18108, and record into a folder made
      // fresh for each run. Pages reach it with `?port=4792&token=video`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4792",
        DISRUPT_TOKEN: "video",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_RECORDINGS: VIDEO_RECORDINGS_FOLDER,
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of its own for the tests of cameras over a network, which connect to
      // a viam-server with Disrupt's clock cameras that they start on 18131, bound to
      // this computer's address on its network, and record and keep dashboards in
      // folders made fresh for each run. Pages reach it with
      // `?port=4808&token=network`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4808",
        DISRUPT_TOKEN: "network",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_RECORDINGS: NETWORK_RECORDINGS_FOLDER,
        DISRUPT_DASHBOARDS: NETWORK_DASHBOARDS_FOLDER,
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of its own for the tests of what modules publish through world state
      // stores, which connect to a viam-server with Disrupt's module that they start
      // on 18113, and record into a folder made fresh for each run.
      // Pages reach it with `?port=4798&token=visuals`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4798",
        DISRUPT_TOKEN: "visuals",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_RECORDINGS: VISUALS_RECORDINGS_FOLDER,
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of its own for the segments tests, which connect to a viam-server
      // with Disrupt's simulated segmenter that they start on 18112, and record into a
      // folder made fresh for each run. Pages reach it with `?port=4797&token=segments`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4797",
        DISRUPT_TOKEN: "segments",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_RECORDINGS: SEGMENTS_RECORDINGS_FOLDER,
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of its own for the calibration tests, which run a viam-server from a
      // configuration file on 18117 with Disrupt's board camera, and save calibrations
      // to that file, keeping its versions in a folder made fresh for each run.
      // Pages reach it with `?port=4802&token=calibration`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4802",
        DISRUPT_TOKEN: "calibration",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_CONFIG_VERSIONS: CALIBRATION_VERSIONS_FOLDER,
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of its own for the rover tests, which connect to viam-servers with
      // Disrupt's simulated rover that they start on 18123 and 18124, drive it, and
      // record into a folder made fresh for each run.
      // Pages reach it with `?port=4804&token=rover`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4804",
        DISRUPT_TOKEN: "rover",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_RECORDINGS: ROVER_RECORDINGS_FOLDER,
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of its own for the dashboards tests, which keeps dashboards in a
      // folder made fresh for each run and serves agents on a socket of its own, and
      // runs a machine from a configuration file on 18127 with Disrupt's simulated arm
      // and rover. Pages reach it with `?port=4806&token=dashboards`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4806",
        DISRUPT_TOKEN: "dashboards",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_DASHBOARDS: DASHBOARDS_FOLDER,
        DISRUPT_AGENT_SOCKET: DASHBOARDS_SOCKET,
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // An engine of its own for the humanoid tests, which run a machine from a
      // configuration file on 18129 with Disrupt's simulated G1, move its arms and set
      // its mode. Pages reach it with `?port=4807&token=humanoid`.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: "4807",
        DISRUPT_TOKEN: "humanoid",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      // A real viam-server with a fake UR5e that has a frame, for the replay tests to
      // plan its moves.
      command: "viam-server -config e2e/fixtures/replay-machine.json",
      port: 18107,
      timeout: 60_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      command: `pnpm exec next dev --port ${UI_PORT}`,
      // Its own build folder, so it does not collide with a desktop app left open.
      env: { DISRUPT_NEXT_DIST_DIR: ".next-e2e" },
      url: `http://localhost:${UI_PORT}`,
      timeout: 120_000,
      reuseExistingServer: !process.env.CI,
    },
  ],
});
