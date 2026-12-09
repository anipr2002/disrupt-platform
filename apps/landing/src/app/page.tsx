import {
  ImportCard,
  PathsCard,
  ScriptsCard,
  TabsCard,
  VariablesCard,
} from "~/components/cards/layouts";
import {
  ImageCard,
  LogCard,
  MapCard,
  MorePanelsCard,
  PlotCard,
  RawMessagesCard,
  ThreeDCard,
} from "~/components/cards/panels";
import {
  BridgeCard,
  CompareCard,
  IndexCard,
  PlaybackCard,
  PublishCard,
  RecordingsCard,
  RosbridgeCard,
  StartCard,
} from "~/components/cards/sources";
import {
  EventsCard,
  ExportCard,
  FilmstripCard,
  GapsCard,
  MemoryCard,
  TracksCard,
} from "~/components/cards/timeline";
import {
  AgentsCard,
  AssistantCard,
  PlatformCard,
  ReadInPlaceCard,
  TeamCard,
} from "~/components/cards/yours";
import { Download } from "~/components/download";
import { Footer } from "~/components/footer";
import { Header } from "~/components/header";
import { Hero } from "~/components/hero";
import { PageLoader } from "~/components/page-loader";
import { Showcase } from "~/components/showcase";

export default function Home() {
  return (
    <>
      <PageLoader />
      <Header />
      <main>
        <Hero />

        <Showcase
          id="sources"
          lead="Open what you already record."
          rest="foxglove_bridge, rosbridge and recordings, live or played back."
          items={[
            {
              title: "foxglove_bridge.",
              body: "All three versions of its WebSocket protocol, from ROS 1, ROS 2 or any program built on its SDK. Every topic arrives with its schema and rate.",
              visual: <BridgeCard />,
            },
            {
              title: "rosbridge.",
              body: "ROS 1 or ROS 2. Each topic's full definition comes from rosapi, and every message arrives as the raw bytes ROS sent.",
              visual: <RosbridgeCard />,
            },
            {
              title: "No bridge running? Start one.",
              body: "Disrupt finds ROS on this computer and in Docker, here or on a robot over SSH, and starts foxglove_bridge or rosbridge with one press. It stops when Disrupt quits.",
              visual: <StartCard />,
            },
            {
              title: "Recordings, on disk or by link.",
              body: "MCAP, ROS 1 bags, ROS 2 .db3 and PX4 ULog, opened by their index, so a large file opens as fast as a small one. Open several and they merge by time.",
              visual: <RecordingsCard />,
            },
            {
              title: "Two reads to open.",
              body: "Disrupt reads the footer, then the summary. A 3 GB MCAP shows every topic, count and time range in 1.7 ms, with 25 MB of memory at peak.",
              visual: <IndexCard />,
            },
            {
              title: "Playback you already know.",
              body: "The speeds, seeks and loop you're used to. Hold playback to a range, and read every time to the nanosecond.",
              visual: <PlaybackCard />,
            },
            {
              title: "Two recordings at once.",
              body: "Open a second recording beside the first. Plot, State Transitions, Map and 3D draw both, and the timeline lists every topic of each.",
              visual: <CompareCard />,
            },
            {
              title: "Publish, call, set.",
              body: "Advertise and publish, call services and set parameters. When the source refuses, you see its reason.",
              visual: <PublishCard />,
            },
          ]}
        />

        <Showcase
          id="panels"
          lead="Every panel you know."
          rest="Decoded in Rust, and thinned to what the screen can show."
          items={[
            {
              title: "Plot.",
              body: "Any number in any message, by its path, through functions like @derivative. The engine thins each series to the pixels it lands on.",
              visual: <PlotCard />,
            },
            {
              title: "3D.",
              body: "Transforms as tf2 keeps them, your robot from its URDF, and point clouds, scene updates, markers, grids and paths in the frame you choose.",
              visual: <ThreeDCard />,
            },
            {
              title: "Image.",
              body: "Raw and compressed pictures and H.264, H.265 or VP9 video, from as many cameras as the robot has. Depth images through the colour maps you already use.",
              visual: <ImageCard />,
            },
            {
              title: "Raw Messages.",
              body: "The message as it was recorded or as it arrived, every field of it.",
              visual: <RawMessagesCard />,
            },
            {
              title: "Log.",
              body: "/rosout as it arrives, each level in its own colour everywhere it shows.",
              visual: <LogCard />,
            },
            {
              title: "Map.",
              body: "GNSS fixes and GeoJSON thinned to the region shown, with map tiles fetched once and kept on disk.",
              visual: <MapCard />,
            },
            {
              title: "And the rest.",
              body: "Gauges, tables, state transitions, diagnostics, teleop, audio and the rest of the panels you know, reading the same schemas and ROS messages.",
              visual: <MorePanelsCard />,
            },
          ]}
        />

        <Showcase
          id="layouts"
          lead="Bring your layouts."
          rest="Your existing layout files open as they are, and save back byte for byte."
          items={[
            {
              title: "Import a layout.",
              body: "Splits, tab stacks, Tab panels and every panel's settings come straight from the layout's JSON. Anything Disrupt can't draw yet is listed and kept, never dropped.",
              visual: <ImportCard />,
            },
            {
              title: "Message paths.",
              body: "The message paths you already write, with slices, filters and functions, completed and checked against the schema as you type.",
              visual: <PathsCard />,
            },
            {
              title: "User scripts.",
              body: "Your existing TypeScript scripts, with their helper modules and schema types, run in workers. What a script returns is a topic like any other.",
              visual: <ScriptsCard />,
            },
            {
              title: "Variables.",
              body: "Stored in the layout as they always were. Set one by slider or by hand, and every path that names it follows.",
              visual: <VariablesCard />,
            },
            {
              title: "Tabs and splits.",
              body: "Up to a hundred panels, one dashboard per source, waiting when you reconnect.",
              visual: <TabsCard />,
            },
          ]}
        />

        <Showcase
          id="timeline"
          lead="See what went missing."
          rest="Every topic as a track under one playhead, live or recorded."
          items={[
            {
              title: "Tracks.",
              body: "Each topic's messages counted for every pixel of the timeline, and each camera's pictures along its own track.",
              visual: <TracksCard />,
            },
            {
              title: "Gaps.",
              body: "Disrupt marks where a topic went quiet against its usual rate, and counts what is missing wherever messages carry sequence numbers.",
              visual: <GapsCard />,
            },
            {
              title: "Filmstrips.",
              body: "Pictures and video keyframes along their tracks, from recordings and from live cameras.",
              visual: <FilmstripCard />,
            },
            {
              title: "Events.",
              body: "Read from MCAP metadata or marked by hand, each with a type. Move one by typing a time or dragging an edge.",
              visual: <EventsCard />,
            },
            {
              title: "Export a range.",
              body: "Shift-drag a range and write it to a new MCAP, latched topics carried in, or to MP4 or GIF painted from the dashboard.",
              visual: <ExportCard />,
            },
            {
              title: "Memory that stays put.",
              body: "Past ten million messages the timeline keeps counts in a fixed budget, so a recording's size does not decide what it costs to look at.",
              visual: <MemoryCard />,
            },
          ]}
        />

        <Showcase
          id="yours"
          lead="Run the paid parts yourself."
          rest="A data platform on your own machines, and the assistant you already pay for."
          items={[
            {
              title: "Your own data platform.",
              body: "Upload recordings to a folder or any S3-compatible bucket, and find them by device and time. SQLite for one computer, PostgreSQL for a team.",
              visual: <PlatformCard />,
            },
            {
              title: "Read where it lies.",
              body: "A recording on the platform is opened by range, its indexes first, so its first tracks show long before the file could have downloaded.",
              visual: <ReadInPlaceCard />,
            },
            {
              title: "Teams, roles, a record.",
              body: "Viewers read, members upload, admins delete. The audit log can only be added to.",
              visual: <TeamCard />,
            },
            {
              title: "The assistant you already pay for.",
              body: "Your own Claude Code or Codex, beside any page, looking at the source you have open, through Disrupt's tools and nothing else.",
              visual: <AssistantCard />,
            },
            {
              title: "Agents, on your terms.",
              body: "Agents on this computer reach Disrupt over MCP. Allow, ask or refuse each group of tools, and every call is on the record.",
              visual: <AgentsCard />,
            },
          ]}
        />

        <section className="flex flex-col items-center px-6 pt-60 pb-32 text-center">
          <h2 className="max-w-[880px] text-[clamp(2.125rem,1.7rem+1.7vw,3.25rem)] leading-[1.05] font-medium tracking-[-0.03em]">
            Open your robot's data.
            <span className="block text-[var(--muted)]">
              Free and open source, for macOS and Linux.
            </span>
          </h2>
          <Download className="mt-8" />
        </section>
      </main>
      <Footer />
    </>
  );
}
