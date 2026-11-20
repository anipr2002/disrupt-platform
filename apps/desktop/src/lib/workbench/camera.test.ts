import { describe, expect, it } from "vitest";
import type { MachineResource } from "@/lib/datalink/client";
import {
  cameraMoment,
  isCamera,
  PictureRate,
  pictureLag,
  rateText,
  sameSources,
  shownCameras,
  toggleCamera,
} from "./camera";

const resource = (api: string): MachineResource => ({
  api,
  name: "x",
  plotted: false,
  problem: null,
});

describe("isCamera", () => {
  it("knows a camera", () => {
    expect(isCamera(resource("rdk:component:camera"))).toBe(true);
  });

  it("says a motor is not one", () => {
    expect(isCamera(resource("rdk:component:motor"))).toBe(false);
  });

  it("says a service named like one is not one", () => {
    expect(isCamera(resource("rdk:service:camera"))).toBe(false);
  });
});

describe("PictureRate", () => {
  it("says nothing until two pictures have arrived", () => {
    const rate = new PictureRate();
    rate.add(0);

    expect(rate.perSecond(0)).toBeNull();
  });

  it("counts pictures a second between the first and the last", () => {
    const rate = new PictureRate();
    for (const ms of [0, 40, 80, 120, 160]) rate.add(ms);

    expect(rate.perSecond(160)).toBe(25);
  });

  it("forgets pictures more than a second old", () => {
    const rate = new PictureRate();
    for (const ms of [0, 10, 20, 1500, 1600]) rate.add(ms);

    expect(rate.perSecond(1600)).toBe(10);
  });

  it("says nothing once pictures have stopped coming", () => {
    const rate = new PictureRate();
    for (const ms of [0, 40, 80]) rate.add(ms);

    expect(rate.perSecond(5000)).toBeNull();
  });
});

describe("rateText", () => {
  it("gives the rate in whole pictures a second", () => {
    expect(rateText(24.4)).toBe("24");
  });

  it("pads a rate under ten so the line keeps its width", () => {
    expect(rateText(9.6).length).toBe(rateText(10).length);
  });

  it("gives a dash of the same width before the rate is known", () => {
    expect(rateText(null).length).toBe(rateText(30).length);
  });
});

describe("sameSources", () => {
  it("matches the same sensors in the same order", () => {
    expect(sameSources(["color", "depth"], ["color", "depth"])).toBe(true);
  });

  it("tells apart a list with another sensor", () => {
    expect(sameSources(["color"], ["color", "depth"])).toBe(false);
  });
});

describe("cameraMoment", () => {
  const S = 1_000_000_000n;
  const end = 1_794_924_309n * S;

  it("shows the moment under the pointer, whatever the plots are doing", () => {
    expect(
      [
        { following: true, playback: false },
        { following: false, playback: false },
        { following: true, playback: true },
      ].map((view) => cameraMoment({ ...view, t1Ns: end }, end - 3n * S)),
    ).toEqual([
      { kind: "at", tNs: end - 3n * S },
      { kind: "at", tNs: end - 3n * S },
      { kind: "at", tNs: end - 3n * S },
    ]);
  });

  it("shows the camera live while the plots follow live data", () => {
    expect(
      cameraMoment({ following: true, playback: false, t1Ns: end }, null),
    ).toEqual({ kind: "live" });
  });

  it("shows the right-hand edge while the plots stay put", () => {
    expect(
      cameraMoment({ following: false, playback: false, t1Ns: end }, null),
    ).toEqual({ kind: "at", tNs: end });
  });

  it("shows the end of a recording played back to its end, not the camera now", () => {
    expect(
      cameraMoment({ following: true, playback: true, t1Ns: end }, null),
    ).toEqual({ kind: "at", tNs: end });
  });
});

describe("pictureLag", () => {
  const S = 1_000_000_000n;

  it("says nothing of a picture taken close to the moment", () => {
    expect(pictureLag(10n * S, 10n * S - 400_000_000n)).toBeNull();
  });

  it("says how long before a picture taken well before it", () => {
    expect(pictureLag(10n * S, 8n * S - 400_000_000n)).toBe("2.4 s before");
  });
});

describe("shownCameras", () => {
  it("shows the machine's first camera until others are chosen", () => {
    expect(shownCameras(null, ["cam1", "cam2"])).toEqual(["cam1"]);
  });

  it("shows those chosen in the machine's order", () => {
    expect(shownCameras(["cam3", "cam1"], ["cam1", "cam2", "cam3"])).toEqual([
      "cam1",
      "cam3",
    ]);
  });

  it("leaves out a camera chosen that the machine no longer has", () => {
    expect(shownCameras(["gone", "cam2"], ["cam1", "cam2"])).toEqual(["cam2"]);
    expect(shownCameras(["gone"], ["cam1", "cam2"])).toEqual(["cam1"]);
  });

  it("shows nothing when there are no cameras", () => {
    expect(shownCameras(["cam1"], [])).toEqual([]);
  });
});

describe("toggleCamera", () => {
  it("adds a camera not shown", () => {
    expect(toggleCamera(["cam1"], "cam2")).toEqual(["cam1", "cam2"]);
  });

  it("takes away a camera shown", () => {
    expect(toggleCamera(["cam1", "cam2"], "cam1")).toEqual(["cam2"]);
  });

  it("keeps the last camera shown", () => {
    expect(toggleCamera(["cam1"], "cam1")).toEqual(["cam1"]);
  });
});
