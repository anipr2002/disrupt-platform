"use client";

import { clsx } from "clsx";
import dynamic from "next/dynamic";
import {
  type CSSProperties,
  type ReactNode,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import type {
  Board,
  BoardSeen,
  Calibration,
  CameraLens,
  CameraPlacement,
  Pixel,
} from "@/lib/datalink/calibration";
import type { ConfigChange, DataLink } from "@/lib/datalink/client";
import {
  AT_ORIGIN,
  agreementWords,
  apartPx,
  boardInParent,
  boardProblem,
  calibrationChanges,
  DEFAULT_BOARD,
  FEWEST_PICTURES,
  looksTheSameTurned,
  type PlaceFields,
  pixelsText,
  placeFromFields,
  predictedCorners,
  withSpread,
} from "@/lib/scene/calibration";
import {
  axesInPicture,
  NO_DISTORTION,
  sameNames,
} from "@/lib/scene/camera-lens";
import type { PlacedScene } from "@/lib/scene/frame-system";
import { type Orientation, orientationAs } from "@/lib/scene/orientation";
import { compose, ORIGIN, type Placement } from "@/lib/scene/pose";
import { fixed } from "@/lib/scene/pose-text";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import { errorSentence } from "@/lib/workbench/sentence";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "../ui/select";
import { FOCUS, NUMBER, PILL_BUTTON } from "../ui/styles";

/** The diff is fetched the first time a calibration is reviewed, as on Configure. */
const MultiFileDiff = dynamic(
  () => import("@pierre/diffs/react").then((diffs) => diffs.MultiFileDiff),
  { ssr: false, loading: () => <p className="text-zinc-500">Reading…</p> },
);

const DIFF_OPTIONS = {
  diffStyle: "unified",
  disableFileHeader: true,
  overflow: "wrap",
  hunkSeparators: "line-info",
  themeType: "light",
  preferredHighlighter: "shiki-js",
} as const;

const DIFF_STYLE = {
  "--diffs-font-family": "var(--font-mono)",
  "--diffs-header-font-family": "var(--font-sans)",
  "--diffs-font-size": "12px",
  "--diffs-line-height": "20px",
} as CSSProperties;

/** At most this many looks for the board a second: each decodes a picture on the engine. */
const LOOK_EVERY_MS = 100;
/** The same frame axes colours as the Scene's, muted the same way. */
const AXES = ["#ef4444", "#16a34a", "#3b82f6"];
/** Corners found, in the first signal colour: they are data, measured off the picture. */
const FOUND = SERIES_COLORS[0];
/** Where the camera, as configured or as solved, puts the board: the second. */
const PREDICTED = SERIES_COLORS[1];

const PRIMARY = `h-8 rounded-full bg-zinc-900 px-3.5 font-medium text-white hover:bg-zinc-700 disabled:pointer-events-none disabled:opacity-40 ${PILL_BUTTON}`;
const QUIET = `px-3 text-zinc-600 hover:bg-zinc-100 hover:text-zinc-900 disabled:pointer-events-none disabled:opacity-40 ${PILL_BUTTON}`;

/** A picture of the board kept for the lens. */
interface Taken {
  tNs: bigint;
  corners: Pixel[];
}

/** A picture of the board at a known place, kept for where the camera is. */
interface PlacedTaken extends Taken {
  boardInParent: Placement;
}

type Saving =
  | { kind: "idle" }
  /** What saving would change, worked out against `base`, the file as read. */
  | {
      kind: "reviewing";
      base: string;
      changes: ConfigChange[];
      before: string;
      after: string;
    }
  | { kind: "saving" }
  | { kind: "saved" }
  /** `elsewhere` when the file changed since it was read, so nothing was saved. */
  | { kind: "failed"; words: string; elsewhere: boolean };

/**
 * Calibrating the camera called `camera`, beside the Scene: its picture live, with the
 * board's corners as found and as the camera's lens and place put them; pictures of
 * the board taken for its lens and for where it is; the numbers solved, each with its
 * spread; and saving them to the configuration, after a look at what changes.
 */
export function CalibrationPanel({
  link,
  camera,
  placedRef,
  active = true,
  onClose,
}: {
  link: DataLink;
  camera: string;
  /** The scene as it stands now, for where the camera and the board's frame are. */
  placedRef: React.RefObject<PlacedScene | null>;
  /**
   * False while the panel is put away for build or move mode: it keeps its pictures
   * and numbers, but stops looking at the camera.
   */
  active?: boolean;
  onClose: () => void;
}) {
  const [board, setBoard] = useState<Board>(DEFAULT_BOARD);
  const [boardFields, setBoardFields] = useState({
    columns: String(DEFAULT_BOARD.columns),
    rows: String(DEFAULT_BOARD.rows),
    square: String(DEFAULT_BOARD.square_mm),
  });
  const [lens, setLens] = useState<CameraLens | null>(null);
  const [pictures, setPictures] = useState<Taken[]>([]);
  const [solved, setSolved] = useState<Calibration | null>(null);
  const [solveProblem, setSolveProblem] = useState<string | null>(null);
  const [boardFrame, setBoardFrame] = useState("world");
  const [placeFields, setPlaceFields] = useState<PlaceFields>(AT_ORIGIN);
  /**
   * Whether the person has said where the board is. Until then nothing is predicted,
   * since the default place is a guess, not where the board lies.
   */
  const [placeSaid, setPlaceSaid] = useState(false);
  const [placings, setPlacings] = useState<PlacedTaken[]>([]);
  const [placed, setPlaced] = useState<CameraPlacement | null>(null);
  const [placeProblem, setPlaceProblem] = useState<string | null>(null);
  const [saving, setSaving] = useState<Saving>({ kind: "idle" });
  /** Where saving is reviewed and answered, brought into sight as either happens. */
  const saveSection = useRef<HTMLElement>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new step of saving is what brings it into sight
  useEffect(() => {
    if (saving.kind !== "idle" && saving.kind !== "saving") {
      saveSection.current?.scrollIntoView({ block: "nearest" });
    }
  }, [saving.kind]);

  const canvas = useRef<HTMLCanvasElement>(null);
  const found = useRef<HTMLParagraphElement>(null);
  const off = useRef<HTMLParagraphElement>(null);
  /** The two Take buttons, open only while the newest look has the whole board. */
  const takes = useRef<(HTMLButtonElement | null)[]>([]);
  /** The newest look at the board, as drawn: what "Take" keeps. */
  const latest = useRef<BoardSeen | null>(null);
  /** What the overlay needs, read by the loop each time it draws. */
  const overlay = useRef({
    board,
    lens: null as {
      intrinsics: Calibration["intrinsics"];
      distortion: Calibration["distortion"];
    } | null,
    cameraWorld: null as Placement | null,
    boardWorld: null as Placement | null,
    /** Whether the camera is drawn where it was found, not where it is configured. */
    found: false,
  });

  const frameWorld = useCallback(
    (name: string): Placement | null => {
      if (name === "world") return ORIGIN;
      return (
        placedRef.current?.frames.find((f) => f.name === name)?.world ?? null
      );
    },
    [placedRef],
  );
  const cameraFrame = () =>
    placedRef.current?.frames.find((f) => f.name === camera) ?? null;

  // What the camera says of its lens, once, for the numbers it has now.
  useEffect(() => {
    let live = true;
    link
      .cameraLens(camera)
      .then((reported) => live && setLens(reported))
      .catch(() => live && setLens(null));
    return () => {
      live = false;
    };
  }, [link, camera]);

  // The lens and places the overlay draws with: the solved ones once there are any.
  const boardPlace = placeFromFields(placeFields);
  useEffect(() => {
    const scene = cameraFrame();
    const parentWorld = scene ? frameWorld(scene.parent) : null;
    overlay.current = {
      board,
      lens: solved
        ? solved
        : lens?.intrinsics
          ? {
              intrinsics: lens.intrinsics,
              distortion: lens.distortion ?? NO_DISTORTION,
            }
          : null,
      cameraWorld:
        placed && parentWorld
          ? compose(parentWorld, placed.cameraInParent)
          : (scene?.world ?? null),
      found: placed !== null,
      boardWorld:
        !placeSaid || typeof boardPlace === "string"
          ? null
          : (() => {
              const world = frameWorld(boardFrame);
              return world ? compose(world, boardPlace) : null;
            })(),
    };
  });

  // The picture, live, with the board as found and as the camera puts it. Live data:
  // drawn straight into the canvas and the lines under it, never through React.
  useEffect(() => {
    if (!active) return;
    let live = true;
    let after: bigint | undefined;
    const run = async () => {
      while (live) {
        const started = performance.now();
        try {
          const seen = await link.board(camera, overlay.current.board, after);
          if (!live) return;
          after = seen.tNs;
          const picture = await link.image(camera, undefined, seen.tNs);
          const bitmap = await createImageBitmap(
            new Blob([picture.bytes as Uint8Array<ArrayBuffer>], {
              type: picture.mime,
            }),
          );
          if (!live) {
            bitmap.close();
            return;
          }
          latest.current = seen;
          draw(bitmap, seen);
          bitmap.close();
        } catch (error) {
          if (!live) return;
          latest.current = null;
          for (const button of takes.current) {
            if (button) button.dataset.board = "false";
          }
          if (found.current) {
            found.current.textContent = errorSentence(error);
            found.current.dataset.found = "0";
          }
          await wait(1000);
        }
        await wait(LOOK_EVERY_MS - (performance.now() - started));
      }
    };

    const draw = (bitmap: ImageBitmap, seen: BoardSeen) => {
      const target = canvas.current;
      const context = target?.getContext("2d");
      if (!target || !context) return;
      if (target.width !== bitmap.width || target.height !== bitmap.height) {
        target.width = bitmap.width;
        target.height = bitmap.height;
      }
      context.drawImage(bitmap, 0, 0);
      // Lines a CSS pixel and a half wide, whatever the picture's size on screen.
      const scale = bitmap.width / Math.max(1, target.clientWidth);
      const {
        board: shown,
        lens: drawnLens,
        cameraWorld,
        boardWorld,
      } = overlay.current;
      // Each frame's axes, where the camera as configured would see them.
      if (drawnLens && cameraWorld) {
        for (const frame of placedRef.current?.frames ?? []) {
          if (frame.name === camera) continue;
          const axes = axesInPicture(
            drawnLens.intrinsics,
            drawnLens.distortion,
            cameraWorld,
            frame.world,
            50,
          );
          if (!axes) continue;
          axes.ends.forEach((end, k) => {
            if (!end) return;
            context.strokeStyle = AXES[k];
            context.globalAlpha = 0.8;
            context.lineWidth = 1.5 * scale;
            context.beginPath();
            context.moveTo(...axes.origin);
            context.lineTo(...end);
            context.stroke();
          });
        }
        context.globalAlpha = 1;
      }
      // Where the camera as configured puts the board at its known place.
      const predicted =
        drawnLens && cameraWorld && boardWorld
          ? predictedCorners(
              shown,
              drawnLens.intrinsics,
              drawnLens.distortion,
              cameraWorld,
              boardWorld,
            )
          : null;
      if (predicted) {
        context.strokeStyle = PREDICTED;
        context.lineWidth = 1.5 * scale;
        for (const [u, v] of predicted) {
          context.beginPath();
          context.arc(u, v, 3.5 * scale, 0, 2 * Math.PI);
          context.stroke();
        }
      }
      if (seen.corners) {
        context.fillStyle = FOUND;
        seen.corners.forEach(([u, v], k) => {
          context.beginPath();
          context.arc(u, v, (k === 0 ? 4 : 2.5) * scale, 0, 2 * Math.PI);
          context.fill();
        });
      }
      for (const button of takes.current) {
        if (button) button.dataset.board = seen.corners ? "true" : "false";
      }
      const words = found.current;
      if (words) {
        words.dataset.found = String(seen.corners?.length ?? 0);
        words.dataset.tNs = String(seen.tNs);
        words.textContent = seen.corners
          ? `Board found: ${seen.corners.length} corners in ${seen.foundMs.toFixed(1)} ms.`
          : `Show the whole board: all ${shown.columns} × ${shown.rows} inner corners.`;
      }
      const apart =
        predicted && seen.corners
          ? apartPx(predicted, seen.corners)
          : Number.NaN;
      if (off.current) {
        off.current.hidden = !Number.isFinite(apart);
        off.current.dataset.apartPx = Number.isFinite(apart)
          ? apart.toFixed(3)
          : "";
        off.current.textContent = `${
          overlay.current.found ? "Placed as found" : "As configured"
        }, the camera puts the board ${pixelsText(apart)} from where it is seen.`;
      }
    };
    void run();
    return () => {
      live = false;
    };
  }, [link, camera, placedRef, active]);

  // The lens, solved again whenever the pictures change: it takes milliseconds.
  useEffect(() => {
    if (pictures.length < FEWEST_PICTURES) {
      setSolved(null);
      setSolveProblem(null);
      return;
    }
    let live = true;
    const width = latest.current?.widthPx ?? lens?.intrinsics?.width_px ?? 0;
    const height = latest.current?.heightPx ?? lens?.intrinsics?.height_px ?? 0;
    link
      .calibrate(
        board,
        width,
        height,
        pictures.map((p) => p.corners),
      )
      .then((calibration) => {
        if (!live) return;
        setSolved(calibration);
        setSolveProblem(null);
      })
      .catch((error: unknown) => {
        if (!live) return;
        setSolved(null);
        setSolveProblem(errorSentence(error));
      });
    return () => {
      live = false;
    };
  }, [link, board, pictures, lens]);

  // Where the camera is, solved again whenever its pictures or its lens change.
  useEffect(() => {
    const using = solved ?? (lens?.intrinsics ? lens : null);
    if (placings.length === 0 || !using?.intrinsics) {
      setPlaced(null);
      setPlaceProblem(
        placings.length > 0
          ? "Find the lens first, or give the camera intrinsics."
          : null,
      );
      return;
    }
    let live = true;
    link
      .placeCamera(
        board,
        using.intrinsics,
        using.distortion ?? NO_DISTORTION,
        placings.map((p) => ({
          corners: p.corners,
          boardInParent: p.boardInParent,
        })),
      )
      .then((placement) => {
        if (!live) return;
        setPlaced(placement);
        setPlaceProblem(null);
      })
      .catch((error: unknown) => {
        if (!live) return;
        setPlaced(null);
        setPlaceProblem(errorSentence(error));
      });
    return () => {
      live = false;
    };
  }, [link, board, placings, solved, lens]);

  const takeForLens = () => {
    const seen = latest.current;
    if (!seen?.corners) return;
    const corners = seen.corners;
    setPictures((now) =>
      now.some((p) => p.tNs === seen.tNs)
        ? now
        : [...now, { tNs: seen.tNs, corners }],
    );
    setSaving({ kind: "idle" });
  };

  const sayPlace = (fields: PlaceFields) => {
    setPlaceFields(fields);
    setPlaceSaid(true);
  };

  const takeForPlace = () => {
    const seen = latest.current;
    const scene = cameraFrame();
    if (!seen?.corners || !scene || typeof boardPlace === "string") return;
    const parentWorld = frameWorld(scene.parent);
    const boardFrameWorld = frameWorld(boardFrame);
    if (!parentWorld || !boardFrameWorld) return;
    const corners = seen.corners;
    const taken: PlacedTaken = {
      tNs: seen.tNs,
      corners,
      boardInParent: boardInParent(parentWorld, boardFrameWorld, boardPlace),
    };
    setPlacings((now) =>
      now.some((p) => p.tNs === seen.tNs) ? now : [...now, taken],
    );
    setSaving({ kind: "idle" });
  };

  const changeBoard = (fields: typeof boardFields) => {
    setBoardFields(fields);
    const next = {
      columns: Number(fields.columns),
      rows: Number(fields.rows),
      square_mm: Number(fields.square),
    };
    if (boardProblem(next) === null) {
      setBoard(next);
      // Pictures of another board are no use for this one.
      setPictures([]);
      setPlacings([]);
    }
  };

  /**
   * Works out what saving would change in the file as it is now, through the engine's
   * `change_config`, which writes nothing yet: the diff to look at before saving. Run
   * again after a change made elsewhere, it puts this calibration on the new file.
   */
  const review = async () => {
    try {
      const { text } = await link.config();
      const changes = calibrationChanges(text, camera, {
        intrinsics: solved?.intrinsics,
        distortion: solved?.distortion,
        placement: placed?.cameraInParent,
      });
      if ("problem" in changes) {
        setSaving({
          kind: "failed",
          words: `${changes.problem}.`,
          elsewhere: false,
        });
        return;
      }
      const { before, after } = await link.changeConfig(changes, {
        base: text,
      });
      setSaving({ kind: "reviewing", base: text, changes, before, after });
    } catch (error) {
      setSaving({
        kind: "failed",
        words: errorSentence(error),
        elsewhere: false,
      });
    }
  };

  /** Saves what was reviewed, refused if the file has changed since it was read. */
  const save = async (base: string, changes: ConfigChange[]) => {
    setSaving({ kind: "saving" });
    try {
      await link.changeConfig(changes, { base, save: true });
      setSaving({ kind: "saved" });
    } catch (error) {
      const words = errorSentence(error);
      setSaving({
        kind: "failed",
        words,
        elsewhere: /changed elsewhere/i.test(words),
      });
    }
  };

  const boardWords = boardProblem({
    columns: Number(boardFields.columns),
    rows: Number(boardFields.rows),
    square_mm: Number(boardFields.square),
  });
  const turnedBoard = looksTheSameTurned(board);
  const frames = [
    "world",
    ...(placedRef.current?.frames ?? [])
      .map((f) => f.name)
      .filter((name) => name !== "world" && name !== camera),
  ];
  const now = lens?.intrinsics ?? null;
  // Written as viam-server would read it back, near the pole too.
  const placedOv = placed
    ? ovOf(orientationAs("ov_degrees", placed.cameraInParent.rotation))
    : null;

  return (
    <aside
      data-testid="calibration"
      data-camera={camera}
      aria-label={`Calibrate ${camera}`}
      onKeyDown={(event) => {
        if (event.key === "Escape") onClose();
      }}
      className="flex h-full flex-col gap-4 overflow-y-auto px-4 pt-16 pb-6 text-[13px]"
    >
      <header className="flex items-baseline gap-2">
        <h2 className="truncate font-semibold tracking-tighter text-zinc-900">
          Calibrate {camera}
        </h2>
        <button
          type="button"
          onClick={onClose}
          title="Close (Escape)"
          className={`ml-auto ${QUIET}`}
        >
          Close
        </button>
      </header>

      <section className="flex flex-col gap-1.5">
        <canvas
          ref={canvas}
          data-testid="calibration-picture"
          className="aspect-[4/3] w-full rounded-lg bg-zinc-100 object-contain outline outline-1 -outline-offset-1 outline-black/10"
        />
        <p
          ref={found}
          data-testid="calibration-found"
          aria-live="polite"
          className="text-pretty text-zinc-500"
        >
          Looking for the board…
        </p>
        <p
          ref={off}
          hidden
          data-testid="calibration-off"
          className="text-pretty text-zinc-500"
        />
        <Legend />
      </section>

      <section className="flex flex-wrap items-baseline gap-x-1.5 gap-y-1 text-zinc-500">
        <span>Board</span>
        <SmallNumber
          label="Inner corners along the board"
          value={boardFields.columns}
          onChange={(columns) => changeBoard({ ...boardFields, columns })}
        />
        <span>×</span>
        <SmallNumber
          label="Inner corners across the board"
          value={boardFields.rows}
          onChange={(rows) => changeBoard({ ...boardFields, rows })}
        />
        <span>inner corners,</span>
        <SmallNumber
          label="Square size in millimetres"
          value={boardFields.square}
          onChange={(square) => changeBoard({ ...boardFields, square })}
        />
        <span>mm squares</span>
        {boardWords && (
          <p className="w-full text-pretty text-zinc-900">{boardWords}.</p>
        )}
      </section>

      <Section
        title="Lens"
        note="Tilt the board a different way for each picture, and reach the corners of the view."
      >
        <div className="flex items-center gap-2">
          <button
            type="button"
            ref={(button) => {
              takes.current[0] = button;
            }}
            data-testid="calibration-take"
            data-board="false"
            onClick={takeForLens}
            className={`${PRIMARY} data-[board=false]:pointer-events-none data-[board=false]:opacity-40`}
          >
            Take picture
          </button>
          <span
            data-testid="calibration-count"
            data-count={pictures.length}
            data-last-t-ns={pictures.at(-1)?.tNs.toString() ?? ""}
            className="text-zinc-500"
          >
            <span className={`${NUMBER} text-zinc-900`}>{pictures.length}</span>{" "}
            {pictures.length === 1 ? "picture" : "pictures"}
            {pictures.length < FEWEST_PICTURES &&
              `, ${FEWEST_PICTURES - pictures.length} more to solve`}
          </span>
          {pictures.length > 0 && (
            <button
              type="button"
              onClick={() => setPictures([])}
              className={`ml-auto ${QUIET}`}
            >
              Clear
            </button>
          )}
        </div>
        {solveProblem && (
          <p className="text-pretty text-zinc-900">{solveProblem}</p>
        )}
        {solved && (
          <LensTable
            solved={solved}
            now={now}
            nowDistortion={lens?.distortion ?? null}
          />
        )}
        {solved && (
          <PictureErrors
            errors={solved.pictures.map((p) => p.errorPx)}
            onDrop={(k) => setPictures((all) => all.filter((_, n) => n !== k))}
          />
        )}
      </Section>

      <Section
        title="Where it is"
        note="Put the board where you know it is, and take a picture or more."
      >
        <div className="flex flex-wrap items-baseline gap-x-1.5 gap-y-1 text-zinc-500">
          <span>The board lies in</span>
          <Select
            value={boardFrame}
            onValueChange={(next) => {
              if (!next) return;
              setBoardFrame(next);
              setPlaceSaid(true);
            }}
          >
            <SelectTrigger
              aria-label="Frame the board lies in"
              variant="inline"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {frames.map((name) => (
                <SelectItem key={name} value={name}>
                  {name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <span>at</span>
        </div>
        <div className="grid grid-cols-4 gap-1.5">
          {(["x", "y", "z"] as const).map((name) => (
            <Field
              key={name}
              name={name}
              unit="mm"
              fields={placeFields}
              onChange={sayPlace}
            />
          ))}
          <span />
          {(["o_x", "o_y", "o_z", "theta"] as const).map((name) => (
            <Field
              key={name}
              name={name}
              unit={name === "theta" ? "°" : ""}
              fields={placeFields}
              onChange={sayPlace}
            />
          ))}
        </div>
        {typeof boardPlace === "string" && (
          <p className="text-pretty text-zinc-900">{boardPlace}.</p>
        )}
        {turnedBoard ? (
          <p className="text-pretty text-zinc-500">
            A board of {board.columns} × {board.rows} looks the same turned half
            round, so it cannot place a camera. Use one with an odd and an even
            count, such as 9 × 6.
          </p>
        ) : (
          <div className="flex items-center gap-2">
            <button
              type="button"
              ref={(button) => {
                takes.current[1] = button;
              }}
              data-testid="calibration-take-place"
              data-board="false"
              disabled={typeof boardPlace === "string"}
              onClick={takeForPlace}
              className={`${PRIMARY} data-[board=false]:pointer-events-none data-[board=false]:opacity-40`}
            >
              Take picture
            </button>
            <span
              data-testid="calibration-place-count"
              className="text-zinc-500"
            >
              <span className={`${NUMBER} text-zinc-900`}>
                {placings.length}
              </span>{" "}
              {placings.length === 1 ? "picture" : "pictures"}
            </span>
            {placings.length > 0 && (
              <button
                type="button"
                onClick={() => setPlacings([])}
                className={`ml-auto ${QUIET}`}
              >
                Clear
              </button>
            )}
          </div>
        )}
        {placeProblem && (
          <p className="text-pretty text-zinc-900">{placeProblem}</p>
        )}
        {placed && placedOv && (
          <div data-testid="calibration-placed" className="flex flex-col gap-1">
            <p className="text-xs text-zinc-500">
              In {cameraFrame()?.parent ?? "its parent"}
            </p>
            <dl className="grid grid-cols-[auto_1fr_auto] gap-x-3 gap-y-0.5">
              {(
                [
                  ["x", placed.cameraInParent.x, "mm", 2],
                  ["y", placed.cameraInParent.y, "mm", 2],
                  ["z", placed.cameraInParent.z, "mm", 2],
                  ["o_x", placedOv.oX, "", 4],
                  ["o_y", placedOv.oY, "", 4],
                  ["o_z", placedOv.oZ, "", 4],
                  ["theta", placedOv.theta, "°", 3],
                ] as const
              ).map(([name, value, unit, places]) => (
                <div key={name} className="contents">
                  <dt className="text-zinc-500">{name}</dt>
                  <dd
                    data-testid={`calibration-placed-${name}`}
                    data-value={value}
                    className={`${NUMBER} text-right text-zinc-900`}
                  >
                    {fixed(value, places)}
                  </dd>
                  <span className="text-zinc-500">{unit}</span>
                </div>
              ))}
            </dl>
            <p className="text-pretty text-zinc-500">
              Corners put back{" "}
              <span
                data-testid="calibration-place-error"
                data-value={placed.errorPx}
                className={`${NUMBER} text-zinc-900`}
              >
                {pixelsText(placed.errorPx)}
              </span>{" "}
              off. {agreementWords(placed)}
            </p>
          </div>
        )}
      </Section>

      <section ref={saveSection} className="flex flex-col gap-2">
        {saving.kind === "reviewing" ? (
          <>
            <h3 className="text-xs text-zinc-500">
              What saving changes in the configuration
            </h3>
            <div
              data-testid="calibration-diff"
              className="max-h-80 overflow-auto rounded-xl"
              style={DIFF_STYLE}
            >
              <MultiFileDiff
                oldFile={{ name: "config.json", contents: saving.before }}
                newFile={{ name: "config.json", contents: saving.after }}
                options={DIFF_OPTIONS}
                disableWorkerPool
              />
            </div>
            <div className="flex gap-2">
              <button
                type="button"
                data-testid="calibration-save"
                onClick={() => void save(saving.base, saving.changes)}
                className={PRIMARY}
              >
                Save to the configuration
              </button>
              <button
                type="button"
                onClick={() => setSaving({ kind: "idle" })}
                className={QUIET}
              >
                Not now
              </button>
            </div>
          </>
        ) : (
          <button
            type="button"
            data-testid="calibration-review"
            disabled={(!solved && !placed) || saving.kind === "saving"}
            onClick={() => void review()}
            className={`self-start ${PRIMARY}`}
          >
            Review and save
          </button>
        )}
        {saving.kind === "saved" && (
          <p
            data-testid="calibration-saved"
            className="text-pretty text-zinc-500"
          >
            Saved as a new version. viam-server applies it, and the camera's
            view moves once it has.
          </p>
        )}
        {saving.kind === "failed" && (
          <div
            data-testid="calibration-failed"
            data-elsewhere={saving.elsewhere}
            className="flex flex-col items-start gap-1"
          >
            <p className="text-pretty text-zinc-900">{saving.words}</p>
            {saving.elsewhere && (
              <button
                type="button"
                data-testid="calibration-rebase"
                onClick={() => void review()}
                title="Read the file again and put this calibration on it, to review and save"
                className={`${PILL_BUTTON} -ml-2.5 px-2.5 font-medium text-indigo-600 hover:bg-indigo-50`}
              >
                Put my calibration on the new file
              </button>
            )}
          </div>
        )}
      </section>
    </aside>
  );
}

/**
 * The cameras of the machine connected, to offer calibrating one when it is selected
 * in the Scene; none while a recording plays back, whose machine cannot be changed.
 */
export function useCameraNames(link: DataLink, playback: boolean): string[] {
  const [names, setNames] = useState<string[]>([]);
  useEffect(() => {
    if (playback) {
      setNames([]);
      return;
    }
    let live = true;
    // Asked again every two seconds: a camera a module is still building when the
    // Scene opens is listed only once it is ready.
    const ask = () =>
      link
        .cameras()
        .then(
          (cameras) =>
            live &&
            setNames((now) => (sameNames(now, cameras) ? now : cameras)),
        )
        .catch(() => undefined);
    void ask();
    const every = setInterval(() => void ask(), 2000);
    return () => {
      live = false;
      clearInterval(every);
    };
  }, [link, playback]);
  return names;
}

/** What the marks on the picture are. */
function Legend() {
  return (
    <p className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-zinc-500">
      <span className="flex items-center gap-1">
        <span className="size-2 rounded-full" style={{ background: FOUND }} />
        corners found
      </span>
      <span className="flex items-center gap-1">
        <span
          className="size-2 rounded-full border-[1.5px]"
          style={{ borderColor: PREDICTED }}
        />
        where the camera puts them
      </span>
    </p>
  );
}

function Section({
  title,
  note,
  children,
}: {
  title: string;
  note: string;
  children: ReactNode;
}) {
  return (
    <section className="flex flex-col gap-2">
      <div>
        <h3 className="font-semibold tracking-tighter text-zinc-900">
          {title}
        </h3>
        <p className="text-pretty text-zinc-500">{note}</p>
      </div>
      {children}
    </section>
  );
}

function SmallNumber({
  label,
  value,
  onChange,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
}) {
  return (
    <input
      aria-label={label}
      inputMode="decimal"
      autoComplete="off"
      value={value}
      onChange={(event) => onChange(event.target.value)}
      className={`h-6 w-10 rounded-md bg-zinc-100 px-1.5 text-center text-zinc-900 ${NUMBER} ${FOCUS}`}
    />
  );
}

function Field({
  name,
  unit,
  fields,
  onChange,
}: {
  name: keyof PlaceFields;
  unit: string;
  fields: PlaceFields;
  onChange: (fields: PlaceFields) => void;
}) {
  return (
    <label className="flex min-w-0 flex-col gap-0.5 text-xs text-zinc-500">
      <span>
        {name}
        {unit && ` ${unit}`}
      </span>
      <input
        aria-label={`Board ${name}`}
        inputMode="decimal"
        autoComplete="off"
        value={fields[name]}
        onChange={(event) =>
          onChange({ ...fields, [name]: event.target.value })
        }
        className={`h-7 min-w-0 rounded-md bg-zinc-100 px-1.5 text-[13px] text-zinc-900 ${NUMBER} ${FOCUS}`}
      />
    </label>
  );
}

/** The lens found, each number with its spread, beside what the camera says now. */
function LensTable({
  solved,
  now,
  nowDistortion,
}: {
  solved: Calibration;
  now: Calibration["intrinsics"] | null;
  nowDistortion: Calibration["distortion"] | null;
}) {
  const rows = [
    ["fx", solved.intrinsics.fx, solved.spread.fx, now?.fx],
    ["fy", solved.intrinsics.fy, solved.spread.fy, now?.fy],
    ["ppx", solved.intrinsics.ppx, solved.spread.ppx, now?.ppx],
    ["ppy", solved.intrinsics.ppy, solved.spread.ppy, now?.ppy],
    ["rk1", solved.distortion.rk1, solved.spread.rk1, nowDistortion?.rk1],
    ["rk2", solved.distortion.rk2, solved.spread.rk2, nowDistortion?.rk2],
    ["rk3", solved.distortion.rk3, solved.spread.rk3, nowDistortion?.rk3],
    ["tp1", solved.distortion.tp1, solved.spread.tp1, nowDistortion?.tp1],
    ["tp2", solved.distortion.tp2, solved.spread.tp2, nowDistortion?.tp2],
  ] as const;
  return (
    <div data-testid="calibration-lens" className="flex flex-col gap-1">
      <div className="grid grid-cols-[auto_1fr_auto_1fr] items-baseline gap-x-3 gap-y-0.5">
        <span />
        <span className="text-right text-xs text-zinc-500">found</span>
        <span />
        <span className="text-right text-xs text-zinc-500">now</span>
        {rows.map(([name, value, spread, before]) => {
          const [shown, plusMinus] = withSpread(value, spread);
          return (
            <div key={name} className="contents">
              <span className="text-zinc-500">{name}</span>
              <span
                data-testid={`calibration-${name}`}
                data-value={value}
                className={`${NUMBER} text-right text-zinc-900`}
              >
                {shown}
              </span>
              <span className={`${NUMBER} text-xs text-zinc-400`}>
                {plusMinus}
              </span>
              <span className={`${NUMBER} text-right text-zinc-500`}>
                {before === undefined ? "–" : before.toFixed(placesIn(shown))}
              </span>
            </div>
          );
        })}
      </div>
      <p className="text-pretty text-zinc-500">
        Corners put back{" "}
        <span
          data-testid="calibration-error"
          data-value={solved.errorPx}
          className={`${NUMBER} text-zinc-900`}
        >
          {pixelsText(solved.errorPx)}
        </span>{" "}
        off, root mean square, over{" "}
        <span className={NUMBER}>{solved.pictures.length}</span> pictures. Under
        0.5 px is good; over 1 px, take them again.
      </p>
    </div>
  );
}

/** Each picture's error, worst marked, each one droppable. */
function PictureErrors({
  errors,
  onDrop,
}: {
  errors: number[];
  onDrop: (index: number) => void;
}) {
  const worst = Math.max(...errors);
  return (
    <ul className="flex flex-wrap gap-1">
      {errors.map((error, k) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: pictures are numbered in the order taken
        <li key={k}>
          <button
            type="button"
            onClick={() => onDrop(k)}
            title={`Leave out picture ${k + 1}`}
            className={clsx(
              `h-6 rounded-full px-2 text-xs ${NUMBER} ${FOCUS}`,
              "bg-zinc-100 hover:bg-zinc-200",
              error === worst && errors.length > 1
                ? "text-zinc-900"
                : "text-zinc-500",
            )}
          >
            {k + 1}: {error.toFixed(2)}
          </button>
        </li>
      ))}
    </ul>
  );
}

/** An orientation vector's numbers, by the names the panel gives them. */
const ovOf = (o: Orientation) => ({
  oX: o.value.x ?? 0,
  oY: o.value.y ?? 0,
  oZ: o.value.z ?? 0,
  theta: o.value.th ?? 0,
});

/** How many places a number is written to. */
const placesIn = (written: string) => written.split(".")[1]?.length ?? 0;

const wait = (ms: number) =>
  new Promise<void>((resolve) => setTimeout(resolve, Math.max(0, ms)));
