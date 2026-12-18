// Feed tape recorder: reads a contest as the overlays do (the host contest,
// the contest plugin's board and latest runs, and the show, with an overlay
// key) every POLL ms and writes each change as one JSON line:
// {t, board?|runs?|contest?|show?}
// where t is ms of real time since the first read. Usage:
//   node record.mjs <server> <contest> <key> <out.jsonl> [poll_ms]
import { createWriteStream } from 'node:fs';
import { performance } from 'node:perf_hooks';

const [server, contest, key, out, pollArg] = process.argv.slice(2);
const POLL = Number(pollArg ?? 100);
const headers = { 'X-Broadcast-Key': key };
const get = async (path) => {
  const r = await fetch(`${server}${path}`, { headers });
  if (!r.ok) throw new Error(`${path}: ${r.status}`);
  return r.text();
};
const sink = createWriteStream(out);
const t0 = performance.now();
const last = {};
const contestInfo = JSON.parse(await get(`/api/v1/contests/${contest}/spectate`));
const type = contestInfo.contest_type;
sink.write(JSON.stringify({ t: 0, header: { contest, type, wall_ms: Date.now(), poll_ms: POLL } }) + '\n');
const paths = {
  show: `/api/v1/p/studio/api/plugins/studio/contests/${contest}/show`,
  contest: `/api/v1/contests/${contest}/spectate`,
  board: `/api/v1/p/${type}/api/plugins/${type}/contests/${contest}/board`,
  runs: `/api/v1/p/${type}/api/plugins/${type}/contests/${contest}/runs`,
};
let reads = 0, writes = 0, failures = 0, ended = 0;
for (;;) {
  const started = performance.now();
  await Promise.all(
    Object.entries(paths).map(async ([name, path]) => {
      try {
        const text = await get(path);
        reads++;
        if (text !== last[name]) {
          last[name] = text;
          writes++;
          sink.write(`{"t":${Math.round(performance.now() - t0)},"${name}":${text}}\n`);
        }
      } catch (e) {
        failures++;
        if (failures % 50 === 1) console.error(String(e));
      }
    }),
  );
  const state = last.contest && JSON.parse(last.contest);
  if (state && Date.parse(state.end_time) + 60_000 < Date.now()) ended++;
  if (ended > 3) break;
  if (reads % 600 < 3) console.log(`reads ${reads} writes ${writes} failures ${failures}`);
  const wait = POLL - (performance.now() - started);
  if (wait > 0) await new Promise((r) => setTimeout(r, wait));
}
sink.end();
console.log(`done: reads ${reads} writes ${writes} failures ${failures}`);
