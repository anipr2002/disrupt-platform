/**
 * Draws decimated signals with WebGL2, one horizontal lane per signal.
 *
 * Deliberately free of React: it owns a canvas and is told what to draw. Each bucket
 * contributes two vertices (its min and its max) at the same x, joined into a line
 * strip, so a bucket spanning thousands of samples still shows its full vertical
 * extent. Empty buckets break the strip instead of being bridged.
 */

import type { Frame } from "@/lib/datalink/frame";

const VERTEX_SHADER = `#version 300 es
in vec2 aPoint;        // x in clip space, y as the raw signal value
uniform vec2 uValue;   // (centre of the value range, 1 / half the range)
uniform vec2 uLane;    // (lane centre in clip space, lane half-height in clip space)
void main() {
  float normalised = (aPoint.y - uValue.x) * uValue.y;
  gl_Position = vec4(aPoint.x, uLane.x + normalised * uLane.y, 0.0, 1.0);
}`;

const FRAGMENT_SHADER = `#version 300 es
precision mediump float;
uniform vec3 uColor;
out vec4 outColor;
void main() { outColor = vec4(uColor, 1.0); }`;

/** Share of each lane's height the trace may occupy, leaving a gap between lanes. */
const LANE_FILL = 0.84;

/** How quickly a lane's range shrinks back after a spike leaves the window, per frame. */
const RANGE_RELAX = 0.02;

const PALETTE: [number, number, number][] = [
  [0.36, 0.72, 1.0],
  [0.45, 0.87, 0.6],
  [1.0, 0.72, 0.36],
  [0.93, 0.5, 0.78],
  [0.67, 0.6, 1.0],
  [0.4, 0.86, 0.86],
];

export interface DrawStats {
  vertices: number;
  drawCalls: number;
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
  private readonly buffer: WebGLBuffer;
  private readonly uValue: WebGLUniformLocation | null;
  private readonly uLane: WebGLUniformLocation | null;
  private readonly uColor: WebGLUniformLocation | null;

  private vertices = new Float32Array(0);
  /** Displayed value range per signal, eased so lanes do not jump every frame. */
  private readonly ranges = new Map<number, { lo: number; hi: number }>();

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
    this.uColor = gl.getUniformLocation(program, "uColor");

    this.vao = gl.createVertexArray();
    this.buffer = gl.createBuffer();
    gl.bindVertexArray(this.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.buffer);
    const aPoint = gl.getAttribLocation(program, "aPoint");
    gl.enableVertexAttribArray(aPoint);
    gl.vertexAttribPointer(aPoint, 2, gl.FLOAT, false, 0, 0);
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

  draw(frame: Frame): DrawStats {
    const gl = this.gl;
    gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    gl.clearColor(0.043, 0.051, 0.063, 1);
    gl.clear(gl.COLOR_BUFFER_BIT);
    // biome-ignore lint/correctness/useHookAtTopLevel: WebGL's useProgram is not a React hook
    gl.useProgram(this.program);
    gl.bindVertexArray(this.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.buffer);

    const needed = frame.buckets * 4; // two vertices per bucket, two floats each
    if (this.vertices.length < needed) this.vertices = new Float32Array(needed);
    const vertices = this.vertices;

    const laneCount = Math.max(1, frame.series.length);
    const laneHalfHeight = (1 / laneCount) * LANE_FILL;
    const stats: DrawStats = { vertices: 0, drawCalls: 0 };

    frame.series.forEach((series, lane) => {
      // Build the strip, recording where each unbroken run starts and ends.
      const runs: number[] = [];
      let count = 0;
      let runStart = -1;
      let lo = Number.POSITIVE_INFINITY;
      let hi = Number.NEGATIVE_INFINITY;

      for (let b = 0; b < frame.buckets; b++) {
        const min = series.minMax[b * 2];
        const max = series.minMax[b * 2 + 1];
        if (Number.isNaN(min)) {
          if (runStart >= 0) runs.push(runStart, count - runStart);
          runStart = -1;
          continue;
        }
        if (runStart < 0) runStart = count;
        const x = ((b + 0.5) / frame.buckets) * 2 - 1;
        vertices[count * 2] = x;
        vertices[count * 2 + 1] = min;
        vertices[count * 2 + 2] = x;
        vertices[count * 2 + 3] = max;
        count += 2;
        if (min < lo) lo = min;
        if (max > hi) hi = max;
      }
      if (runStart >= 0) runs.push(runStart, count - runStart);
      if (count === 0) return;

      const range = this.easeRange(series.signalId, lo, hi);
      const halfRange = Math.max((range.hi - range.lo) / 2, 1e-9);
      const color = PALETTE[series.signalId % PALETTE.length];

      gl.bufferData(
        gl.ARRAY_BUFFER,
        vertices.subarray(0, count * 2),
        gl.DYNAMIC_DRAW,
      );
      gl.uniform2f(this.uValue, (range.hi + range.lo) / 2, 1 / halfRange);
      // Lane 0 sits at the top of the canvas.
      gl.uniform2f(
        this.uLane,
        1 - ((lane + 0.5) / laneCount) * 2,
        laneHalfHeight,
      );
      gl.uniform3f(this.uColor, color[0], color[1], color[2]);
      for (let r = 0; r < runs.length; r += 2) {
        gl.drawArrays(gl.LINE_STRIP, runs[r], runs[r + 1]);
        stats.drawCalls++;
      }
      stats.vertices += count;
    });

    return stats;
  }

  /** Grows a lane's range immediately and shrinks it gradually. */
  private easeRange(signalId: number, lo: number, hi: number) {
    const range = this.ranges.get(signalId);
    if (!range) {
      const fresh = { lo, hi };
      this.ranges.set(signalId, fresh);
      return fresh;
    }
    range.lo = lo < range.lo ? lo : range.lo + (lo - range.lo) * RANGE_RELAX;
    range.hi = hi > range.hi ? hi : range.hi + (hi - range.hi) * RANGE_RELAX;
    return range;
  }

  dispose(): void {
    const gl = this.gl;
    gl.deleteBuffer(this.buffer);
    gl.deleteVertexArray(this.vao);
    gl.deleteProgram(this.program);
  }
}
