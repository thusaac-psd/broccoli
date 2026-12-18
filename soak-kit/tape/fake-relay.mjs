// A stand-in relay for a replay: it reports every team's feeds to the
// server every 2 seconds, as the real relay does, following a feed timeline
// drawn once from a seed and written out, so the scorecard judges every cut
// against the same truth.
//   node fake-relay.mjs <server> <contest> <relay_key> <overlay_key> <speed> <timeline.json> [seed]
//
// The timeline, in contest seconds from the start:
//   - 3% of teams never send anything;
//   - 2% send a webcam but never a screen;
//   - every other team, in each contest hour, drops both feeds with
//     chance 0.15 for 30 to 240 contest seconds.
import { writeFileSync } from 'node:fs';

const [server, contest, relayKey, overlayKey, speedArg, timelineOut, seedArg] =
  process.argv.slice(2);
const SPEED = Number(speedArg);
const SEED = Number(seedArg ?? 20261217);
const REPORT_MS = 2_000;

const get = async (path, key) => {
  const r = await fetch(`${server}${path}`, { headers: { 'X-Broadcast-Key': key } });
  if (!r.ok) throw new Error(`${path}: ${r.status} ${await r.text()}`);
  return r.json();
};

// splitmix64 on BigInt, for a stream of floats in [0, 1).
let state = BigInt(SEED);
const random = () => {
  state = (state + 0x9e3779b97f4a7c15n) & 0xffffffffffffffffn;
  let z = state;
  z = ((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n) & 0xffffffffffffffffn;
  z = ((z ^ (z >> 27n)) * 0x94d049bb133111ebn) & 0xffffffffffffffffn;
  z ^= z >> 31n;
  return Number(z >> 11n) / 2 ** 53;
};

const spectate = await get(`/api/v1/contests/${contest}/spectate`, overlayKey);
const type = spectate.contest_type;
const start = Date.parse(spectate.start_time);
const lengthS = (Date.parse(spectate.end_time) - start) / 1000 * SPEED;
// The board lists the teams once it has any; wait for it.
let rows = [];
while (rows.length === 0) {
  rows = (await get(`/api/v1/p/${type}/api/plugins/${type}/contests/${contest}/board`, overlayKey)).rows ?? [];
  if (rows.length === 0) await new Promise((done) => setTimeout(done, 1_000));
}
const teams = rows.map((row) => row.user_id).sort((a, b) => a - b);

const timeline = { seed: SEED, speed: SPEED, start_ms: start, length_s: lengthS, teams: {} };
for (const team of teams) {
  const roll = random();
  if (roll < 0.03) {
    timeline.teams[team] = { kind: 'never', drops: [] };
    continue;
  }
  const kind = roll < 0.05 ? 'no-screen' : 'up';
  const drops = [];
  for (let hour = 0; hour * 3600 < lengthS; hour++) {
    if (random() < 0.15) {
      const from = Math.round(hour * 3600 + random() * 3600);
      const to = Math.min(lengthS, from + Math.round(30 + random() * 210));
      if (from < lengthS) drops.push([from, to]);
    }
  }
  timeline.teams[team] = { kind, drops };
}
writeFileSync(timelineOut, JSON.stringify(timeline, null, 1));

const config = await get(`/api/v1/p/studio/api/plugins/studio/contests/${contest}/relay/config`, relayKey);
const report = `${server}${config.report_path}`;
const bytes = new Map();

const up = (team, feed, at) => {
  const t = timeline.teams[team];
  if (t.kind === 'never') return false;
  if (t.kind === 'no-screen' && feed.startsWith('screen')) return false;
  return !t.drops.some(([from, to]) => at >= from && at < to);
};

let reports = 0;
for (;;) {
  const at = ((Date.now() - start) / 1000) * SPEED;
  const feeds = [];
  for (const team of teams) {
    if (timeline.teams[team].kind === 'never') continue;
    for (const feed of ['cam', 'screen', 'cam-thumb', 'screen-thumb']) {
      const path = `c${contest}/u${team}/${feed}`;
      const ready = up(team, feed, at);
      if (!ready && !bytes.has(path)) continue;
      const sent = (bytes.get(path) ?? 0) + (ready ? (feed.endsWith('thumb') ? 40_000 : 400_000) : 0);
      bytes.set(path, sent);
      feeds.push({ path, ready, readers: ready ? 1 : 0, bytes_received: sent });
    }
  }
  const r = await fetch(report, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ feeds, addresses: ['10.0.0.2'] }),
  });
  if (!r.ok) console.error(`report: ${r.status} ${await r.text()}`);
  reports++;
  if (reports % 150 === 1) console.log(`report ${reports} at contest ${Math.round(at)} s, ${feeds.filter((f) => f.ready).length} feeds up`);
  if (at > lengthS + 120 * SPEED) break;
  await new Promise((done) => setTimeout(done, REPORT_MS));
}
console.log('done');
