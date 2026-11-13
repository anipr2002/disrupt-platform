// Spike driver: probes the webview's graphics support, then times the two transports.
// Results go back to Rust through `report`, which prints them and quits the app.

const { invoke, Channel } = window.__TAURI__.core;

const logEl = document.getElementById('log');
function log(msg) {
  logEl.textContent += msg + '\n';
  invoke('log', { msg }).catch(() => {});
}

// Wall clock in microseconds. WebKit rounds performance.now() to 1 ms, so latency
// figures below are only good to about a millisecond.
const nowUs = () => (performance.timeOrigin + performance.now()) * 1000;

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function summarise(values) {
  if (values.length === 0) return null;
  const sorted = Float64Array.from(values).sort();
  const at = (q) => sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))];
  const round = (v) => Math.round(v * 100) / 100;
  return { p50: round(at(0.5)), p99: round(at(0.99)), max: round(sorted[sorted.length - 1]) };
}

// ---------------------------------------------------------------- capability probe

async function probe() {
  const out = {
    userAgent: navigator.userAgent,
    devicePixelRatio: window.devicePixelRatio,
    crossOriginIsolated: window.crossOriginIsolated,
    sharedArrayBuffer: typeof SharedArrayBuffer !== 'undefined',
    offscreenCanvas: typeof OffscreenCanvas !== 'undefined',
    worker: typeof Worker !== 'undefined',
    videoDecoder: typeof VideoDecoder !== 'undefined',
    rtcPeerConnection: typeof RTCPeerConnection !== 'undefined',
    webTransport: typeof WebTransport !== 'undefined',
    webgpu: { present: 'gpu' in navigator },
    webgl2: { present: false },
  };

  if (out.webgpu.present) {
    try {
      const adapter = await navigator.gpu.requestAdapter();
      out.webgpu.adapter = adapter !== null;
      if (adapter) {
        const info = adapter.info ?? {};
        out.webgpu.vendor = info.vendor;
        out.webgpu.architecture = info.architecture;
        const device = await adapter.requestDevice();
        out.webgpu.device = device !== null;
        out.webgpu.maxBufferSize = device.limits.maxBufferSize;
        device.destroy();
      }
    } catch (e) {
      out.webgpu.error = String(e);
    }
  }

  const gl = document.createElement('canvas').getContext('webgl2');
  if (gl) {
    const dbg = gl.getExtension('WEBGL_debug_renderer_info');
    out.webgl2 = {
      present: true,
      renderer: dbg ? gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER),
      maxTextureSize: gl.getParameter(gl.MAX_TEXTURE_SIZE),
      floatTextures: gl.getExtension('EXT_color_buffer_float') !== null,
    };
  }

  if (out.offscreenCanvas) {
    try {
      out.offscreenWebgl2 = new OffscreenCanvas(16, 16).getContext('webgl2') !== null;
    } catch (e) {
      out.offscreenWebgl2 = String(e);
    }
  }
  return out;
}

// ---------------------------------------------------------------- WebGL2 draw cost

// Draws `series` line strips of `points` vertices each, every frame, and reports the
// time between animation frames. Anything above ~16.7 ms means dropped frames at 60 Hz.
async function renderBench() {
  const canvas = document.getElementById('gl');
  canvas.width = canvas.clientWidth * devicePixelRatio;
  canvas.height = canvas.clientHeight * devicePixelRatio;
  const gl = canvas.getContext('webgl2', { antialias: false });
  if (!gl) return { error: 'no webgl2 context' };

  const compile = (type, src) => {
    const s = gl.createShader(type);
    gl.shaderSource(s, src);
    gl.compileShader(s);
    return s;
  };
  const prog = gl.createProgram();
  gl.attachShader(prog, compile(gl.VERTEX_SHADER, `#version 300 es
    in vec2 p; uniform float yOff; uniform float phase;
    void main() { gl_Position = vec4(p.x, p.y * 0.02 + yOff + phase, 0.0, 1.0); }`));
  gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, `#version 300 es
    precision mediump float; out vec4 c; void main() { c = vec4(0.3, 0.8, 1.0, 1.0); }`));
  gl.linkProgram(prog);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) return { error: gl.getProgramInfoLog(prog) };
  gl.useProgram(prog);
  const yOff = gl.getUniformLocation(prog, 'yOff');
  const phase = gl.getUniformLocation(prog, 'phase');

  const results = [];
  const loads = [
    { series: 50, points: 4000 },     // what min/max decimation would actually send
    { series: 200, points: 8000 },
    { series: 100, points: 100000 },  // undecimated, 10 M vertices
    { series: 100, points: 500000 },  // undecimated, 50 M vertices
  ];

  for (const load of loads) {
    const data = new Float32Array(load.points * 2);
    for (let i = 0; i < load.points; i++) {
      data[i * 2] = (i / (load.points - 1)) * 2 - 1;
      data[i * 2 + 1] = Math.sin(i * 0.01) + (Math.random() - 0.5);
    }
    const vbo = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, vbo);
    gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    gl.viewport(0, 0, canvas.width, canvas.height);

    const frames = 90;
    const deltas = [];
    const draws = [];
    const pixel = new Uint8Array(4);
    const fired = await new Promise((resolve) => {
      let last = 0;
      let n = 0;
      const guard = setTimeout(() => resolve(false), 20000);
      const tick = (t) => {
        if (last) deltas.push(t - last);
        last = t;
        const t0 = performance.now();
        gl.clear(gl.COLOR_BUFFER_BIT);
        gl.uniform1f(phase, Math.sin(t * 0.001) * 0.01);
        for (let s = 0; s < load.series; s++) {
          gl.uniform1f(yOff, (s / load.series) * 1.9 - 0.95);
          gl.drawArrays(gl.LINE_STRIP, 0, load.points);
        }
        // readPixels blocks until the GPU has really drawn everything above, so
        // drawMs is true cost, not just the time to queue commands.
        gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
        draws.push(performance.now() - t0);
        if (++n < frames) requestAnimationFrame(tick);
        else { clearTimeout(guard); resolve(true); }
      };
      requestAnimationFrame(tick);
    });
    gl.deleteBuffer(vbo);

    const entry = {
      ...load,
      verticesPerFrame: load.series * load.points,
      framesMeasured: deltas.length,
      frameMs: summarise(deltas.slice(10)), // skip warm-up; capped by the display/power mode
      drawMs: summarise(draws.slice(10)),
      drawMsMean: Math.round((draws.slice(10).reduce((a, b) => a + b, 0) / Math.max(1, draws.length - 10)) * 100) / 100,
      completed: fired,
    };
    results.push(entry);
    log(`render ${JSON.stringify(entry)}`);
    if (!fired) break; // do not pile heavier loads onto a webview that already stalled
  }
  return results;
}

// ---------------------------------------------------------------- transport timing

// Counts frames for one run and resolves when all arrived or the deadline passed.
function collector(expected, timeoutMs) {
  const latencies = [];
  let bytes = 0;
  let received = 0;
  let outOfOrder = 0;
  let lastSeq = -1;
  let lastAt = 0;
  let finish;
  const done = new Promise((r) => (finish = r));
  const timer = setTimeout(() => finish('timeout'), timeoutMs);

  return {
    done,
    onFrame(payload) {
      const buf = payload instanceof ArrayBuffer ? payload : new Uint8Array(payload).buffer;
      const view = new DataView(buf);
      const sentUs = Number(view.getBigUint64(0, true));
      const seq = view.getUint32(8, true);
      const now = nowUs();
      latencies.push((now - sentUs) / 1000);
      if (seq < lastSeq) outOfOrder++;
      lastSeq = seq;
      lastAt = now;
      bytes += buf.byteLength;
      if (++received === expected) {
        clearTimeout(timer);
        finish('complete');
      }
    },
    result: () => ({ received, bytes, outOfOrder, lastAt, latencies }),
  };
}

// Tracks the longest gap between animation frames while a run is in flight: a direct
// measure of how badly the transport stalls the UI thread.
function frameGapMonitor() {
  let running = true;
  let last = 0;
  let worst = 0;
  const tick = (t) => {
    if (last) worst = Math.max(worst, t - last);
    last = t;
    if (running) requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  return () => { running = false; return Math.round(worst * 10) / 10; };
}

async function runScenario(transport, scenario, ws) {
  const { size, count, hz } = scenario;
  const timeoutMs = (hz > 0 ? (count / hz) * 1000 : 0) + 30000;
  const col = collector(count, timeoutMs);
  const stopGap = frameGapMonitor();
  const startUs = nowUs();

  if (transport === 'channel') {
    const ch = new Channel();
    ch.onmessage = (m) => col.onFrame(m);
    invoke('chan_stream', { size, count, hz, onFrame: ch }).catch((e) => log(`chan_stream failed: ${e}`));
  } else {
    ws.onmessage = (ev) => col.onFrame(ev.data);
    ws.send(JSON.stringify({ size, count, hz }));
  }

  const outcome = await col.done;
  const worstFrameGapMs = stopGap();
  const r = col.result();
  const elapsedMs = ((r.lastAt || nowUs()) - startUs) / 1000;
  const entry = {
    transport,
    scenario: scenario.name,
    outcome,
    received: r.received,
    expected: count,
    outOfOrder: r.outOfOrder,
    elapsedMs: Math.round(elapsedMs),
    mbPerSec: Math.round((r.bytes / 1048576 / (elapsedMs / 1000)) * 10) / 10,
    framesPerSec: Math.round(r.received / (elapsedMs / 1000)),
    // For paced runs this is delivery latency. For floods it is mostly queueing time.
    latencyMs: summarise(r.latencies),
    worstFrameGapMs,
  };
  log(JSON.stringify(entry));
  return entry;
}

const SCENARIOS = [
  // Floods: peak throughput. 512 B takes Tauri's inline path, 1 KB and up its fetch path.
  { name: 'flood 512B x20000', size: 512, count: 20000, hz: 0 },
  { name: 'flood 1KB x20000', size: 1024, count: 20000, hz: 0 },
  { name: 'flood 64KB x2000', size: 65536, count: 2000, hz: 0 },
  { name: 'flood 1MB x200', size: 1048576, count: 200, hz: 0 },
  // Paced: what the app will really do, one decimated frame per display refresh.
  { name: '60Hz 64KB x300', size: 65536, count: 300, hz: 60 },
  { name: '60Hz 1MB x300', size: 1048576, count: 300, hz: 60 },
  { name: '120Hz 256KB x600', size: 262144, count: 600, hz: 120 },
  { name: '1kHz 256B x3000', size: 256, count: 3000, hz: 1000 },
];

async function openWs() {
  const port = await invoke('ws_port');
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(`ws://127.0.0.1:${port}`);
    ws.binaryType = 'arraybuffer';
    ws.onopen = () => resolve(ws);
    ws.onerror = () => reject(new Error('websocket failed to open'));
    setTimeout(() => reject(new Error('websocket open timed out')), 5000);
  });
}

async function main() {
  const results = { origin: location.origin, visibility: document.visibilityState };
  try {
    await sleep(500); // let the window finish appearing before timing anything
    results.probe = await probe();
    log(`probe ${JSON.stringify(results.probe)}`);

    let ws = null;
    try {
      ws = await openWs();
    } catch (e) {
      results.websocketError = String(e);
      log(`websocket unavailable: ${e}`);
    }

    results.transport = [];
    const mode = await invoke('mode');
    results.mode = mode;
    for (const scenario of mode === 'render' ? [] : SCENARIOS) {
      results.transport.push(await runScenario('channel', scenario));
      await sleep(250);
      if (ws) {
        results.transport.push(await runScenario('websocket', scenario, ws));
        await sleep(250);
      }
    }

    results.render = await renderBench();
  } catch (e) {
    results.fatal = String(e && e.stack ? e.stack : e);
  }
  await invoke('report', { json: JSON.stringify(results) });
}

main();
