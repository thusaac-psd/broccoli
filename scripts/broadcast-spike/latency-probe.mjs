// Measures how late a team feed reaches a browser page: a publisher stamps
// each frame with the time it was made (a row of black and white blocks,
// 40 bits of milliseconds), MediaMTX relays it, and a Chromium page plays it
// over WebRTC (WHEP), reads the stamp off every decoded frame and subtracts
// it from its own clock. Publisher and page run on one machine, so the two
// clocks are one clock.
//
//   node latency-probe.mjs [--relay 127.0.0.1] [--seconds 60]
//                          [--encoder libx264|h264_nvenc|h264_vaapi|h264_qsv]
//                          [--path probe] [--publish rtsp|none] [--readers 1]
//                          [--stagger ms] [--gop seconds]
//
// --publish none measures a stream another process already publishes with
// stamps (a probe on the contest machine, read from the OBS machine; then run
// both machines on the venue's NTP server). Prints one JSON line.

import { spawn } from 'node:child_process';
import { createRequire } from 'node:module';

// Playwright resolves from NODE_PATH too (a global install on the lab machine).
const { chromium } = createRequire(import.meta.url)('playwright');

const args = Object.fromEntries(
  process.argv.slice(2).reduce((pairs, arg, i, all) => {
    if (arg.startsWith('--')) pairs.push([arg.slice(2), all[i + 1]]);
    return pairs;
  }, []),
);
const relay = args.relay ?? '127.0.0.1';
const seconds = Number(args.seconds ?? 60);
const encoder = args.encoder ?? 'libx264';
const path = args.path ?? 'probe';
const publish = args.publish ?? 'rtsp';
const readers = Number(args.readers ?? 1);
// Readers join at random moments over this many ms, as a director clicking
// tiles does: their first-frame times show what the keyframe interval costs.
const stagger = Number(args.stagger ?? 0);
const gop = Number(args.gop ?? 2);

const W = 1280;
const H = 720;
const FPS = 30;
const BITS = 40;
const BLOCK = W / BITS; // 32 px

const encoderArgs = {
  libx264: ['-c:v', 'libx264', '-preset', 'veryfast', '-tune', 'zerolatency'],
  h264_nvenc: ['-c:v', 'h264_nvenc', '-preset', 'p1', '-tune', 'ull'],
  h264_vaapi: [
    '-vaapi_device',
    '/dev/dri/renderD128',
    '-vf',
    'format=nv12,hwupload',
    '-c:v',
    'h264_vaapi',
  ],
  h264_qsv: ['-c:v', 'h264_qsv', '-preset', 'veryfast'],
}[encoder];
if (!encoderArgs) throw new Error(`unknown encoder ${encoder}`);

function frame(nowMs, n) {
  const buf = Buffer.alloc(W * H, 96);
  const stamp = BigInt(nowMs) & ((1n << BigInt(BITS)) - 1n);
  for (let bit = 0; bit < BITS; bit++) {
    const on = (stamp >> BigInt(BITS - 1 - bit)) & 1n;
    const value = on ? 255 : 0;
    for (let y = 0; y < BLOCK; y++) {
      buf.fill(value, y * W + bit * BLOCK, y * W + (bit + 1) * BLOCK);
    }
  }
  // A moving bar keeps the encoder working as it would on a real picture.
  const x = (n * 8) % W;
  for (let y = 200; y < H; y++)
    buf.fill(200, y * W + x, y * W + Math.min(W, x + 64));
  return buf;
}

let publisher;
if (publish === 'rtsp') {
  publisher = spawn(
    'ffmpeg',
    [
      '-hide_banner',
      '-loglevel',
      'error',
      '-f',
      'rawvideo',
      '-pix_fmt',
      'gray',
      '-s',
      `${W}x${H}`,
      '-r',
      String(FPS),
      '-i',
      '-',
      ...encoderArgs,
      '-g',
      String(Math.round(FPS * gop)),
      '-bf',
      '0',
      '-b:v',
      '1M',
      '-maxrate',
      '1M',
      '-bufsize',
      '500k',
      ...(encoder === 'h264_vaapi' ? [] : ['-pix_fmt', 'yuv420p']),
      '-f',
      'rtsp',
      '-rtsp_transport',
      'tcp',
      `rtsp://${relay}:8554/${path}`,
    ],
    { stdio: ['pipe', 'inherit', 'inherit'] },
  );
  let n = 0;
  const start = performance.now();
  const tick = () => {
    if (!publisher.stdin.writable) return;
    publisher.stdin.write(frame(Date.now(), n));
    n += 1;
    const next = start + (n * 1000) / FPS;
    setTimeout(tick, Math.max(0, next - performance.now()));
  };
  tick();
}

const page = `<!doctype html><video id=v autoplay muted playsinline></video><canvas id=c width=${W} height=${BLOCK}></canvas>
<script>
window.samples = []; window.errors = [];
async function play(url) {
  const pc = new RTCPeerConnection();
  pc.addTransceiver('video', { direction: 'recvonly' });
  const v = document.getElementById('v');
  pc.ontrack = (e) => { v.srcObject = e.streams[0] ?? new MediaStream([e.track]); };
  await pc.setLocalDescription(await pc.createOffer());
  await new Promise((r) => { if (pc.iceGatheringState === 'complete') r(); else { pc.onicegatheringstatechange = () => pc.iceGatheringState === 'complete' && r(); setTimeout(r, 1000); } });
  const t0 = performance.now();
  const res = await fetch(url, { method: 'POST', headers: { 'Content-Type': 'application/sdp' }, body: pc.localDescription.sdp });
  if (!res.ok) throw new Error('WHEP ' + res.status);
  await pc.setRemoteDescription({ type: 'answer', sdp: await res.text() });
  const ctx = document.getElementById('c').getContext('2d', { willReadFrequently: true });
  let first = true;
  const onFrame = (now, meta) => {
    if (first) { window.firstFrameMs = performance.now() - t0; first = false; }
    ctx.drawImage(v, 0, 0, ${W}, ${BLOCK}, 0, 0, ${W}, ${BLOCK});
    const px = ctx.getImageData(0, ${BLOCK / 2}, ${W}, 1).data;
    let stamp = 0n;
    for (let bit = 0; bit < ${BITS}; bit++) {
      const lum = px[(bit * ${BLOCK} + ${BLOCK / 2}) * 4];
      stamp = (stamp << 1n) | (lum > 128 ? 1n : 0n);
    }
    const nowMs = BigInt(Math.round(performance.timeOrigin + performance.now())) & ((1n << ${BITS}n) - 1n);
    window.samples.push(Number(nowMs - stamp));
    v.requestVideoFrameCallback(onFrame);
  };
  v.requestVideoFrameCallback(onFrame);
}
</script>`;

const browser = await chromium.launch({
  args: ['--autoplay-policy=no-user-gesture-required'],
});
const results = [];
try {
  // Give the publisher a moment to announce the path.
  await new Promise((r) => setTimeout(r, 2000));
  const pages = [];
  for (let i = 0; i < readers; i++) {
    if (stagger)
      await new Promise((r) => setTimeout(r, Math.random() * stagger));
    const p = await browser.newPage();
    await p.setContent(page);
    await p.evaluate(
      (url) => play(url).catch((e) => window.errors.push(String(e))),
      `http://${relay}:8889/${path}/whep`,
    );
    pages.push(p);
  }
  await new Promise((r) => setTimeout(r, seconds * 1000));
  for (const p of pages) {
    const { samples, errors, firstFrameMs } = await p.evaluate(() => ({
      samples: window.samples,
      errors: window.errors,
      firstFrameMs: window.firstFrameMs,
    }));
    results.push({ samples, errors, firstFrameMs });
  }
} finally {
  await browser.close();
  publisher?.stdin.end();
  publisher?.kill('SIGINT');
}

const pct = (sorted, q) =>
  sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))];
console.log(
  JSON.stringify({
    encoder,
    seconds,
    readers: results.map(({ samples, errors, firstFrameMs }) => {
      // The first second holds the jitter buffer filling; it is not steady state.
      const steady = samples.slice(FPS).sort((a, b) => a - b);
      return {
        frames: samples.length,
        fps: +(samples.length / seconds).toFixed(1),
        firstFrameMs: firstFrameMs && Math.round(firstFrameMs),
        p50: pct(steady, 0.5),
        p95: pct(steady, 0.95),
        p99: pct(steady, 0.99),
        max: steady[steady.length - 1],
        errors,
      };
    }),
  }),
);
