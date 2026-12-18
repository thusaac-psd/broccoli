// What the scorecard does not cover, for a run through the real server:
// the show log by action, cuts to a team the relay stand-in did not have,
// and what the program overlay drew against what the show log says.
//   node extras.mjs <built.json> <log-export.json> <timeline.json> <overlay.jsonl> <tape.jsonl> <teams> [watch.log]
import { createReadStream, readFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
import { createGunzip } from 'node:zlib';

const [builtPath, logPath, timelinePath, overlayPath, tapePath, teamsArg, watchPath] = process.argv.slice(2);
const built = JSON.parse(readFileSync(builtPath, 'utf8'));
const exported = JSON.parse(readFileSync(logPath, 'utf8'));
const timeline = JSON.parse(readFileSync(timelinePath, 'utf8'));
const START = timeline.start_ms;
const L = built.length_ms;
const H = built.holds_from_ms ?? L;
const quantile = (xs, p) => (xs.length ? xs[Math.floor((xs.length - 1) * p)] : null);
const seconds = (ms) => (ms === null ? null : +(ms / 1000).toFixed(1));

// The show log by action, from the contest's start.
const byAction = {};
for (const m of exported.moves ?? []) {
  if (Date.parse(m.at) < START) continue;
  byAction[m.action] = (byAction[m.action] ?? 0) + 1;
}
const lapses = (exported.moves ?? [])
  .filter((m) => m.action === 'auto-lapsed')
  .map((m) => +((Date.parse(m.at) - START) / 60_000).toFixed(1));

// Auto switches the console showed late: each auto-on, auto-off or
// auto-lapsed in the show log against the console's next matching state in
// the watch log (on or waiting after an auto-on, off after the other two).
const SLOW_SWITCH_MS = 3_000;
const consoleStates = watchPath
  ? readFileSync(watchPath, 'utf8')
      .split('\n')
      .map((line) => line.match(/^(\S+Z) console: Auto (on|off|waiting)$/))
      .filter(Boolean)
      .map(([, at, state]) => ({ at: Date.parse(at), state }))
  : [];
const switches = (exported.moves ?? [])
  .filter((m) => ['auto-on', 'auto-off', 'auto-lapsed'].includes(m.action))
  .map((m) => {
    const at = Date.parse(m.at);
    const want = m.action === 'auto-on' ? ['on', 'waiting'] : ['off'];
    const seen = consoleStates.find((c) => c.at >= at && want.includes(c.state));
    return { action: m.action, minute: +((at - START) / 60_000).toFixed(1), ms: seen ? seen.at - at : null };
  });
const slowSwitches = switches.filter((x) => x.ms === null || x.ms > SLOW_SWITCH_MS);

// Cuts to a team the relay stand-in did not have. The server hears of a
// drop through the relay's next report (every 2 s), so a cut in the first
// 10 s of a drop is not counted. Screens are asked for only while results
// are public, so a team without a screen counts only before the freeze.
const GRACE_MS = 10_000;
const down = (team, at) => {
  const t = timeline.teams[team];
  if (!t) return false;
  if (t.kind === 'never') return true;
  if (t.kind === 'no-screen' && at < H) return true;
  return t.drops.some(([from, to]) => at >= from * 1000 + GRACE_MS && at < to * 1000);
};
const teamOf = (s) => (s.shot.scene === 'team' ? s.shot.params.team : s.why?.team);
const unshowable = built.on_air
  .slice(1)
  .filter((s) => teamOf(s) !== undefined && down(teamOf(s), s.at))
  .map((s) => ({ minute: +(s.at / 60_000).toFixed(1), scene: s.shot.scene, team: teamOf(s), why: s.why?.key ?? s.why?.kind }));

// Team names to ids, from the boards on the tape.
const ids = new Map();
let input = createReadStream(tapePath);
if (tapePath.endsWith('.gz')) input = input.pipe(createGunzip());
for await (const line of createInterface({ input, crlfDelay: Infinity })) {
  if (!line.includes('"board"')) continue;
  for (const row of JSON.parse(line).board?.rows ?? []) {
    ids.set(row.display_name, row.user_id);
    if (row.short_name) ids.set(row.short_name, row.user_id);
  }
}

// What the overlay drew, in ms from the contest's start.
const drawn = [];
for (const line of readFileSync(overlayPath, 'utf8').split('\n')) {
  if (!line) continue;
  const { t, scene, names, slots } = JSON.parse(line);
  if (!scene) continue;
  const teams = new Set([...slots, ...names.map((n) => ids.get(n)).filter((id) => id !== undefined)]);
  const last = drawn.at(-1);
  // A redraw of the same shot (a name arriving a frame late) is no cut.
  if (last && last.scene === scene && [...teams].every((id) => last.teams.has(id))) {
    for (const id of teams) last.teams.add(id);
    continue;
  }
  drawn.push({ at: t - START, scene, teams });
}
const covered = Math.min(L, drawn.at(-1)?.at ?? 0);
const matches = (d, shot) =>
  d.scene === shot.scene && (shot.scene !== 'team' || d.teams.has(shot.params.team));

// Every move the log puts on air, and when the overlay drew it. A move
// the overlay never drew before the next move is a miss.
const lags = [];
let missed = 0;
const cuts = built.on_air.slice(1).filter((s) => s.at >= 0 && s.at < covered);
for (const [i, s] of cuts.entries()) {
  const until = cuts[i + 1]?.at ?? covered;
  const d = drawn.find((x) => x.at >= s.at - 1_000 && x.at <= until && matches(x, s.shot));
  if (d) lags.push(Math.max(0, d.at - s.at));
  else missed++;
}
lags.sort((a, b) => a - b);

// The stakes, as scorecard7.mjs defines them, timed to the overlay drawing
// the verdict's team or first solve.
const resulted = new Set();
let tenthAt = Infinity;
for (const v of [...built.verdicts].sort((a, b) => a.at - b.at)) {
  if (!v.accepted) continue;
  resulted.add(v.user_id);
  if (resulted.size === 10) {
    tenthAt = v.at;
    break;
  }
}
const topTen = (v) => v.at > tenthAt && v.rank_before !== undefined && v.rank_before <= 10;
const stakes = built.verdicts.filter((v) => v.accepted && (v.first_solve || topTen(v)) && v.at < covered);
const shows = (d, v) =>
  ((d.scene === 'team' || d.scene === 'split') && d.teams.has(v.user_id)) ||
  (d.scene === 'first-solve' && v.first_solve);
const toAir = (v) => {
  for (const [i, d] of drawn.entries()) {
    const end = drawn[i + 1]?.at ?? covered;
    if (end <= v.at || d.at > v.at + 5 * 60_000) continue;
    if (shows(d, v)) return Math.max(0, d.at - v.at);
  }
  return null;
};
const delays = stakes.map(toAir);
const aired = delays.filter((d) => d !== null).sort((a, b) => a - b);

console.log(
  JSON.stringify(
    {
      teams: Number(teamsArg),
      covered_minutes: +(covered / 60_000).toFixed(1),
      show_log_by_action: byAction,
      auto_lapsed_at_minute: lapses,
      auto_switches: watchPath ? switches.length : null,
      auto_switches_shown_after_3s: watchPath
        ? slowSwitches.map((x) => ({ ...x, seconds: seconds(x.ms), ms: undefined }))
        : null,
      cuts_to_unshowable_team: unshowable.length,
      cuts_to_unshowable_examples: unshowable.slice(0, 10),
      relay_stand_in: {
        never: Object.values(timeline.teams).filter((t) => t.kind === 'never').length,
        no_screen: Object.values(timeline.teams).filter((t) => t.kind === 'no-screen').length,
        drops: Object.values(timeline.teams).reduce((n, t) => n + t.drops.length, 0),
      },
      overlay: {
        moves_on_air: cuts.length,
        drawn: lags.length,
        not_drawn: missed,
        move_to_drawn_seconds: {
          p50: seconds(quantile(lags, 0.5)),
          p90: seconds(quantile(lags, 0.9)),
          max: seconds(lags.at(-1) ?? null),
        },
        stakes: stakes.length,
        stakes_drawn_within_5s: delays.filter((d) => d !== null && d <= 5_000).length,
        stakes_drawn_within_30s: delays.filter((d) => d !== null && d <= 30_000).length,
        verdict_to_drawn_seconds: {
          p50: seconds(quantile(aired, 0.5)),
          p90: seconds(quantile(aired, 0.9)),
          max: seconds(aired.at(-1) ?? null),
        },
      },
    },
    null,
    2,
  ),
);
