// What the server's Auto put on air during the run, from the show log's
// export, with the verdicts and the top ten from the feed tape. Times are
// the server's own, from the contest's start. Writes the shape
// scorecard7.mjs scores.
//   node built.mjs <tape.jsonl.gz> <log-export.json> <out.json>
import { readFileSync, writeFileSync } from 'node:fs';

import { scaledTape } from './scale.mjs';

const [tapePath, logPath, outPath] = process.argv.slice(2);
const SPEED = 1;

// Verdicts as the public feed shows them, with the board before each.
let lengthMs = 0;
let board = null;
let holdsFromMs = null;
const verdicts = new Map();
const tops = []; // the top ten over time, once ten teams have a result
for await (const ev of scaledTape(tapePath, SPEED)) {
  if (ev.length_ms !== undefined) {
    lengthMs = ev.length_ms;
    continue;
  }
  if (ev.board) {
    board = ev.board;
    const resulted = board.rows.filter((r) => !r.disqualified && ((r.solved ?? 0) > 0 || (r.score ?? 0) > 0));
    const top = resulted.length >= 10 ? resulted.filter((r) => r.rank <= 10).map((r) => r.user_id) : [];
    const key = top.join(',');
    if (tops.at(-1)?.key !== key) tops.push({ at: ev.at, key, set: new Set(top) });
    if (board.holds_from_seconds != null) holdsFromMs = board.holds_from_seconds * 1000;
  }
  if (ev.runs) {
    for (const run of ev.runs.runs) {
      if (run.status === 'judged' && !verdicts.has(run.id)) {
        const row = board?.rows.find((r) => r.user_id === run.user_id);
        const j = board?.problems.findIndex((p) => p.label === run.label);
        verdicts.set(run.id, {
          at: ev.at,
          id: run.id,
          user_id: run.user_id,
          label: run.label,
          accepted: run.accepted,
          first_solve: run.first_solve,
          judged_at_ms: run.judged_at_ms,
          submitted_at_ms: run.submitted_at_ms,
          rank_before: row?.rank,
          rejected_before: row && j >= 0 ? (row.cells[j]?.rejected ?? 0) : 0,
        });
      }
    }
  }
}

// The show's moves from the log: Auto's cuts and returns, and moves by
// hand. A page of the standings is no cut. Its time is the server's.
const exported = JSON.parse(readFileSync(logPath, 'utf8'));
const moves = exported.moves ?? exported.show ?? exported.entries ?? [];
const startMs = await contestStartMs(tapePath);
const BOARD = { scene: 'board', params: {} };
const onAir = [{ at: 0, shot: BOARD, why: null }];
let t = 0;
let cuts = 0;
let hand = 0;
for (const m of moves) {
  const at = Date.parse(m.at) - startMs;
  if (at < 0) continue;
  if (m.action === 'auto-cut') {
    cuts++;
    const why = m.note?.why ?? null;
    const team = m.shot.scene === 'team' ? m.shot.params.team : (why?.team ?? undefined);
    onAir.push({ at, shot: m.shot, why, top_ten: team !== undefined && topNow(at).has(team) });
  } else if (m.action === 'auto-return') {
    onAir.push({ at, shot: m.shot ?? BOARD, why: { key: 'back-to-standings' } });
  } else if (m.action === 'take' || m.action === 'undo') {
    hand++;
    onAir.push({ at, shot: m.shot, why: { key: 'by-hand' } });
  }
}
function topNow(now) {
  while (t + 1 < tops.length && tops[t + 1].at <= now) t++;
  return tops[t]?.at <= now ? tops[t].set : new Set();
}

writeFileSync(
  outPath,
  JSON.stringify({
    speed: SPEED,
    length_ms: lengthMs,
    holds_from_ms: holdsFromMs,
    on_air: onAir,
    tops: tops.map(({ at, set }) => ({ at, teams: [...set] })),
    verdicts: [...verdicts.values()],
  }),
);
console.log(`shots ${onAir.length}, auto cuts ${cuts}, by hand ${hand}, verdicts ${verdicts.size}`);

/** The contest's start, from the tape's first read of the contest. */
async function contestStartMs(path) {
  const { createReadStream } = await import('node:fs');
  const { createGunzip } = await import('node:zlib');
  const { createInterface } = await import('node:readline');
  let input = createReadStream(path);
  if (path.endsWith('.gz')) input = input.pipe(createGunzip());
  for await (const line of createInterface({ input, crlfDelay: Infinity })) {
    const row = JSON.parse(line);
    if (row.contest) {
      input.destroy();
      return Date.parse(row.contest.start_time);
    }
  }
  throw new Error('no contest on the tape');
}
