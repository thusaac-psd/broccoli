// A feed tape scaled to contest time, as baseline.mjs scales it: each board
// and runs change at (tape wall time - contest start) x speed, with run and
// board times scaled the same way. Writes the engine runner's input.
//   node scale.mjs <tape.jsonl[.gz]> <speed> | engine-tape > lists.jsonl
import { createReadStream, realpathSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { createInterface } from 'node:readline';
import { createGunzip } from 'node:zlib';

export async function* scaledTape(path, speed) {
  let input = createReadStream(path);
  if (path.endsWith('.gz')) input = input.pipe(createGunzip());
  const lines = createInterface({ input, crlfDelay: Infinity });
  let header = null;
  let startMs = null;
  for await (const line of lines) {
    const row = JSON.parse(line);
    if (row.header) {
      header = row.header;
      continue;
    }
    if (row.contest) {
      // The contest is read again as it changes phase; its times stand.
      if (startMs !== null) continue;
      startMs = Date.parse(row.contest.start_time);
      const endMs = Date.parse(row.contest.end_time);
      yield { length_ms: (endMs - startMs) * speed };
      continue;
    }
    const at = (header.wall_ms + row.t - startMs) * speed;
    if (row.board) {
      const b = row.board;
      yield {
        at,
        board: {
          ...b,
          holds_from_seconds:
            b.holds_from_seconds == null ? b.holds_from_seconds : b.holds_from_seconds * speed,
        },
      };
    }
    if (row.runs) {
      yield {
        at,
        runs: {
          ...row.runs,
          runs: row.runs.runs.map((r) => ({
            ...r,
            contest_seconds: r.contest_seconds * speed,
            judged_at_ms: r.judged_at_ms == null ? null : (r.judged_at_ms - startMs) * speed,
            submitted_at_ms: (r.submitted_at_ms - startMs) * speed,
          })),
        },
      };
    }
  }
}

if (realpathSync(fileURLToPath(import.meta.url)) === realpathSync(process.argv[1])) {
  const [path, speed] = process.argv.slice(2);
  for await (const event of scaledTape(path, Number(speed))) {
    if (!process.stdout.write(JSON.stringify(event) + '\n')) {
      await new Promise((r) => process.stdout.once('drain', r));
    }
  }
}
