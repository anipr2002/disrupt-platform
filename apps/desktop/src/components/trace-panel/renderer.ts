/**
 * Draws signals with WebGL2, into whichever parts of one canvas the caller says each
 * plot occupies.
 *
 * Deliberately free of React: it owns a canvas and is told what to draw.
 *
 * Everything on screen is one kind of shape: a straight stroke with square ends, drawn
 * as an instanced quad so it can be any width. That one shape covers both forms the
 * engine sends:
 *
 * - **Buckets** (many samples per pixel column). Each bucket becomes a vertical stroke
 *   from its min to its max, so a column spanning thousands of samples still shows its
 *   full extent, and neighbouring strokes overlap into a solid band.
 * - **Points** (fewer samples than pixel columns). Consecutive samples are joined by
 *   strokes, and once samples are far enough apart to tell them apart each one also
 *   gets a marker.
 *
 * A line is broken only where the engine says the signal was interrupted. A bucket
 * that merely happens to be empty is drawn across. Those rules live in `strokes.ts`;
 * this file only puts strokes on screen.
 */

import type { Frame, FrameSeries } from "@/lib/datalink/frame";
import { rgb } from "@/lib/workbench/palette";
import { valueTicks } from "@/lib/workbench/ticks";
import { LaneRanges } from "./lanes";
import { clip, LANE_FILL } from "./scene";
import { bucketStrokes, Extent, pointStrokes, Strokes } from "./strokes";

const VERTEX_SHADER = `#version 300 es
in vec2 aCorner;          // which corner of the quad: x and y are each -1 or 1
in vec4 aStroke;          // (x0, value0, x1, value1); x is a fraction of the plot width
uniform vec2 uValue;      // (centre of the value range, 1 / half the range)
uniform vec2 uLane;       // (lane centre in clip space, lane half-height in clip space)
uniform vec2 uColumns;    // (lane's left edge, lane's width), in device pixels
uniform vec2 uViewport;   // canvas size in device pixels
uniform float uHalfWidth; // half the stroke width in device pixels

vec2 toPixels(vec2 point) {
  float y = uLane.x + (point.y - uValue.x) * uValue.y * uLane.y;
  return vec2(uColumns.x + point.x * uColumns.y, (y * 0.5 + 0.5) * uViewport.y);
}

void main() {
  vec2 from = toPixels(aStroke.xy);
  vec2 to = toPixels(aStroke.zw);
  vec2 delta = to - from;
  float len = length(delta);
  // A stroke with no length is a dot: give it a direction so it becomes a square.
  vec2 along = len > 1e-4 ? delta / len : vec2(0.0, 1.0);
  vec2 across = vec2(-along.y, along.x);
  // Widen across the stroke, and lengthen it by the same amount at both ends so
  // strokes that meet at an angle leave no notch.
  vec2 pixel = mix(from, to, aCorner.x * 0.5 + 0.5)
    + (along * aCorner.x + across * aCorner.y) * uHalfWidth;
  gl_Position = vec4(pixel / uViewport * 2.0 - 1.0, 0.0, 1.0);
}`;

const FRAGMENT_SHADER = `#version 300 es
precision mediump float;
uniform vec3 uColor;
out vec4 outColor;
void main() { outColor = vec4(uColor, 1.0); }`;

/** The surface everything is drawn on. */
const SURFACE = rgb("#ffffff");

/** Colour of the faint lines marking the ticks of both axes. */
const GRID_COLOR = rgb("#eeeef1");

/** Width of those lines in CSS pixels. */
const GRID_WIDTH = 1;

/** Width of a trace in CSS pixels. */
const LINE_WIDTH = 1.5;

/** Size of the marker drawn on an individual sample, in CSS pixels. */
const MARKER_WIDTH = 5;

/** One plot, and where on the canvas it is. */
export interface LaneScene {
  /** Identifies the plot from one frame to the next, so its range can ease. */
  key: string;
  /** Rows of the canvas the plot covers, in device pixels from the top. May be partly off the canvas. */
  top: number;
  rows: number;
  /** A range fixed by hand, or null to fit what is in view. */
  fixed: { lo: number; hi: number } | null;
  /** The signals to draw, back to front, each in its colour. */
  series: { signalId: number; color: readonly [number, number, number] }[];
  /** How many value-axis ticks there is room for. */
  maxTicks: number;
  /**
   * Columns of the canvas the plot covers, in device pixels from the left, when it does
   * not span the whole width, as plots side by side on a dashboard do.
   */
  left?: number;
  cols?: number;
  /** The plot's own frame, when plots of different widths each ask for their own. */
  frame?: Frame | null;
  /** The plot's own time ticks, as fractions of its width. */
  timeTicks?: readonly number[];
}

/** What was drawn for one plot, for whoever labels its value axis. */
export interface LaneDrawn {
  key: string;
  lo: number;
  hi: number;
  /** The values that got a grid line. */
  ticks: number[];
}

export interface DrawStats {
  vertices: number;
  drawCalls: number;
  /**
   * False while a plot's value range is still easing towards what is in view, in
   * which case drawing the same frame again would give a different picture.
   */
  settled: boolean;
  /** One entry per plot that is at least partly on the canvas. */
  lanes: LaneDrawn[];
}

function compile(gl: WebGL2RenderingContext, type: number, source: string) {
  const shader = gl.createShader(type);
  if (!shader) throw new Error("could not create shader");
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    throw new Error(`shader failed to compile: ${gl.getShaderInfoLog(shader)}`);
  }
  return shader;
}

export class TraceRenderer {
  private readonly gl: WebGL2RenderingContext;
  private readonly program: WebGLProgram;
  private readonly vao: WebGLVertexArrayObject;
  private readonly corners: WebGLBuffer;
  private readonly strokeBuffer: WebGLBuffer;
  private readonly uValue: WebGLUniformLocation | null;
  private readonly uLane: WebGLUniformLocation | null;
  private readonly uViewport: WebGLUniformLocation | null;
  private readonly uColumns: WebGLUniformLocation | null;
  private readonly uHalfWidth: WebGLUniformLocation | null;
  private readonly uColor: WebGLUniformLocation | null;

  /** Scratch strokes for grid lines. */
  private readonly grid = new Strokes();
  /** Strokes for each signal of the plot being drawn, reused from plot to plot. */
  private readonly built: { lines: Strokes; markers: Strokes }[] = [];
  /** Smallest and largest value in view across the plot being drawn. */
  private readonly extent = new Extent();
  private readonly ranges = new LaneRanges();

  constructor(private readonly canvas: HTMLCanvasElement) {
    const gl = canvas.getContext("webgl2", { antialias: true, alpha: false });
    if (!gl) throw new Error("WebGL2 is not available");
    this.gl = gl;

    const program = gl.createProgram();
    gl.attachShader(program, compile(gl, gl.VERTEX_SHADER, VERTEX_SHADER));
    gl.attachShader(program, compile(gl, gl.FRAGMENT_SHADER, FRAGMENT_SHADER));
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      throw new Error(
        `program failed to link: ${gl.getProgramInfoLog(program)}`,
      );
    }
    this.program = program;
    this.uValue = gl.getUniformLocation(program, "uValue");
    this.uLane = gl.getUniformLocation(program, "uLane");
    this.uViewport = gl.getUniformLocation(program, "uViewport");
    this.uColumns = gl.getUniformLocation(program, "uColumns");
    this.uHalfWidth = gl.getUniformLocation(program, "uHalfWidth");
    this.uColor = gl.getUniformLocation(program, "uColor");

    this.vao = gl.createVertexArray();
    gl.bindVertexArray(this.vao);

    // The four corners of one quad, shared by every stroke.
    this.corners = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, this.corners);
    gl.bufferData(
      gl.ARRAY_BUFFER,
      new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]),
      gl.STATIC_DRAW,
    );
    const aCorner = gl.getAttribLocation(program, "aCorner");
    gl.enableVertexAttribArray(aCorner);
    gl.vertexAttribPointer(aCorner, 2, gl.FLOAT, false, 0, 0);

    // One entry per stroke.
    this.strokeBuffer = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, this.strokeBuffer);
    const aStroke = gl.getAttribLocation(program, "aStroke");
    gl.enableVertexAttribArray(aStroke);
    gl.vertexAttribPointer(aStroke, 4, gl.FLOAT, false, 0, 0);
    gl.vertexAttribDivisor(aStroke, 1);
  }

  /** Matches the drawing buffer to the canvas's size on screen. Returns its width. */
  resize(): number {
    const ratio = window.devicePixelRatio || 1;
    const width = Math.max(1, Math.round(this.canvas.clientWidth * ratio));
    const height = Math.max(1, Math.round(this.canvas.clientHeight * ratio));
    if (this.canvas.width !== width || this.canvas.height !== height) {
      this.canvas.width = width;
      this.canvas.height = height;
    }
    return width;
  }

  /**
   * Draws each plot in `lanes` from the data in `frame`, with a faint vertical line at
   * each position in `timeTicks` (fractions of the plot's width).
   *
   * A signal the frame has no data for is simply not drawn: that happens for a moment
   * whenever a plot is added or scrolled into view, until the next frame arrives.
   */
  draw(
    frame: Frame | null,
    lanes: readonly LaneScene[],
    timeTicks: readonly number[] = [],
  ): DrawStats {
    const gl = this.gl;
    const { width, height } = this.canvas;
    const ratio = window.devicePixelRatio || 1;

    gl.viewport(0, 0, width, height);
    gl.disable(gl.SCISSOR_TEST);
    gl.clearColor(SURFACE[0], SURFACE[1], SURFACE[2], 1);
    gl.clear(gl.COLOR_BUFFER_BIT);
    // biome-ignore lint/correctness/useHookAtTopLevel: WebGL's useProgram is not a React hook
    gl.useProgram(this.program);
    gl.bindVertexArray(this.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.strokeBuffer);
    gl.uniform2f(this.uViewport, width, height);
    // Each plot clips its own drawing, so nothing spills into its neighbours.
    gl.enable(gl.SCISSOR_TEST);

    const seriesOf = (shown: Frame | null | undefined) => {
      const byId = new Map<number, FrameSeries>();
      for (const series of shown?.series ?? [])
        byId.set(series.signalId, series);
      return byId;
    };
    const shared = seriesOf(frame);
    const stats: DrawStats = {
      vertices: 0,
      drawCalls: 0,
      settled: true,
      lanes: [],
    };
    const paint = (
      strokes: Strokes,
      color: readonly [number, number, number],
      widthCss: number,
    ) => {
      if (strokes.length === 0) return;
      gl.uniform3f(this.uColor, color[0], color[1], color[2]);
      gl.uniform1f(this.uHalfWidth, (widthCss * ratio) / 2);
      gl.bufferData(
        gl.ARRAY_BUFFER,
        strokes.data.subarray(0, strokes.length),
        gl.DYNAMIC_DRAW,
      );
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, strokes.length / 4);
      stats.vertices += strokes.length;
      stats.drawCalls++;
    };

    this.ranges.startFrame();
    for (const lane of lanes) {
      const visible = clip(lane, height);
      if (!visible) continue;

      const left = lane.left ?? 0;
      const cols = lane.cols ?? width;
      if (cols <= 0) continue;
      const byId = lane.frame === undefined ? shared : seriesOf(lane.frame);
      const plotWidth = cols / ratio;
      gl.uniform2f(this.uColumns, left, cols);

      // First pass: build every signal's strokes, which also finds the range in view.
      this.extent.reset();
      lane.series.forEach((entry, i) => {
        this.built[i] ??= { lines: new Strokes(), markers: new Strokes() };
        const { lines, markers } = this.built[i];
        const series = byId.get(entry.signalId);
        if (!series) {
          lines.reset(0);
          markers.reset(0);
        } else if (series.form === "buckets") {
          markers.reset(0);
          bucketStrokes(series.pairs, lines, this.extent);
        } else {
          pointStrokes(series.pairs, plotWidth, lines, markers, this.extent);
        }
      });

      let range = lane.fixed;
      if (range) this.ranges.forget(lane.key);
      else range = this.ranges.ease(lane.key, this.extent);
      const ticks = valueTicks(range.lo, range.hi, lane.maxTicks);
      stats.lanes.push({ key: lane.key, lo: range.lo, hi: range.hi, ticks });

      // Scissor rows count from the bottom of the canvas; ours count from the top.
      gl.scissor(left, height - visible.top - visible.rows, cols, visible.rows);
      const centre = 1 - ((lane.top + lane.rows / 2) / height) * 2;
      const halfHeight = lane.rows / height;

      // Time ticks run the full height of the plot: with this range, a value of -1
      // is its bottom edge and 1 its top.
      const ticksX = lane.timeTicks ?? timeTicks;
      this.grid.reset(ticksX.length);
      for (const x of ticksX) this.grid.add(x, -1, x, 1);
      gl.uniform2f(this.uValue, 0, 1);
      gl.uniform2f(this.uLane, centre, halfHeight);
      paint(this.grid, GRID_COLOR, GRID_WIDTH);

      const halfRange = Math.max((range.hi - range.lo) / 2, 1e-9);
      gl.uniform2f(this.uValue, (range.hi + range.lo) / 2, 1 / halfRange);
      gl.uniform2f(this.uLane, centre, halfHeight * LANE_FILL);
      this.grid.reset(ticks.length);
      for (const value of ticks) this.grid.add(-0.1, value, 1.1, value);
      paint(this.grid, GRID_COLOR, GRID_WIDTH);

      lane.series.forEach((entry, i) => {
        paint(this.built[i].lines, entry.color, LINE_WIDTH);
        paint(this.built[i].markers, entry.color, MARKER_WIDTH);
      });
    }

    gl.disable(gl.SCISSOR_TEST);
    stats.settled = this.ranges.settled;
    return stats;
  }

  dispose(): void {
    const gl = this.gl;
    gl.deleteBuffer(this.corners);
    gl.deleteBuffer(this.strokeBuffer);
    gl.deleteVertexArray(this.vao);
    gl.deleteProgram(this.program);
  }
}
