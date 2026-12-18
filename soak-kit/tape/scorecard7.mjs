// v7: stakes are first solves and top-ten accepts; v6's are an appendix.
// v5: the share of team shots on a top-ten team (the top ten at the cut,
// from the column 2 run's record of the board, or a third argument's).
// v4: a place counts as top ten only once ten teams have a result (the
// tenth team's first accepted verdict on the public feed); the longest shot
// is split into the standings and the rest, since the standings page.
// v3: stakes leave out a top-ten team's rejected run, which gets its own
// row; the v2 definition is kept as an appendix; on air within 5 s is
// reported beside within 30 s.
// The scorecard of one director run (built.mjs output),
// for the whole contest and for each window: before the freeze, the freeze
// hour, and the last ten minutes.
//   node scorecard7.mjs <run.json> <teams> [tops-from-run.json]
import { readFileSync } from 'node:fs';

const [path, teamsArg, topsPath] = process.argv.slice(2);
const run = JSON.parse(readFileSync(path, 'utf8'));
const tops = (topsPath ? JSON.parse(readFileSync(topsPath, 'utf8')) : run).tops ?? [];
const topAt = (at) => {
  let set = [];
  for (const x of tops) {
    if (x.at > at) break;
    set = x.teams;
  }
  return set;
};
const TEAMS = Number(teamsArg);
const AFTER_MS = 30_000;
const SOON_MS = 5_000;
const LATE_MS = 5 * 60_000;
const shots = run.on_air;
const L = run.length_ms;
const H = run.holds_from_ms ?? L;
const min = (ms) => +(ms / 60_000).toFixed(2);

const shows = (shot, v) =>
  (shot.scene === 'team' && shot.params.team === v.user_id) ||
  (shot.scene === 'first-solve' && v.first_solve && shot.params.problem === v.label);
// When the tenth team has a result: its first accepted verdict.
const resulted = new Set();
let tenthAt = Infinity;
for (const v of [...run.verdicts].sort((a, b) => a.at - b.at)) {
  if (!v.accepted) continue;
  resulted.add(v.user_id);
  if (resulted.size === 10) {
    tenthAt = v.at;
    break;
  }
}
const topTen = (v) => v.at > tenthAt && v.rank_before !== undefined && v.rank_before <= 10;
// Stakes, v7: a first solve, or an accepted run of a team in the top ten.
const stakes = run.verdicts.filter((v) => v.accepted && (v.first_solve || topTen(v)));
// The v3 to v6 definition, for the appendix: also any accept after four or
// more rejected runs.
const stakesV6 = run.verdicts.filter(
  (v) => v.accepted && (v.first_solve || topTen(v) || v.rejected_before >= 4),
);
// Its own row: a rejected run of a team in the top ten.
const topTenRejections = run.verdicts.filter((v) => !v.accepted && topTen(v));
// The v2 definition, for the appendix: both of the above.
const stakesV2 = run.verdicts.filter(
  (v) => (v.accepted && v.first_solve) || topTen(v) || (v.accepted && v.rejected_before >= 4),
);
// When verdict `v`'s shot is first on air from the verdict on, if within
// LATE_MS: 0 when it already was.
const toAir = (v) => {
  const from = v.at;
  for (const [i, s] of shots.entries()) {
    const end = shots[i + 1]?.at ?? L;
    if (end <= from || s.at > from + LATE_MS) continue;
    if (shows(s.shot, v)) return Math.max(0, s.at - from);
  }
  return null;
};
const quantile = (xs, p) => (xs.length ? xs[Math.floor((xs.length - 1) * p)] : null);

function timing(verdicts, from, to) {
  const st = verdicts.filter((v) => v.at >= from && v.at < to);
  const delays = st.map(toAir);
  const aired = delays.filter((d) => d !== null).sort((a, b) => a - b);
  return {
    verdicts: st.length,
    on_air_at_verdict: delays.filter((d) => d === 0).length,
    on_air_within_5s: delays.filter((d) => d !== null && d <= SOON_MS).length,
    on_air_within_30s: delays.filter((d) => d !== null && d <= AFTER_MS).length,
    verdict_to_air_seconds: {
      p50: aired.length ? quantile(aired, 0.5) / 1000 : null,
      p90: aired.length ? quantile(aired, 0.9) / 1000 : null,
      max: aired.length ? aired.at(-1) / 1000 : null,
      not_within_5_min: delays.filter((d) => d === null).length,
    },
  };
}

function window(from, to) {
  const inside = (at) => at >= from && at < to;
  const cuts = shots.slice(1).filter((s) => inside(s.at));
  let longest = 0;
  let longestStandings = 0;
  for (const [i, s] of shots.entries()) {
    const a = Math.max(s.at, from);
    const b = Math.min(shots[i + 1]?.at ?? L, to);
    if (b <= a) continue;
    if (s.shot.scene === 'board') longestStandings = Math.max(longestStandings, b - a);
    else longest = Math.max(longest, b - a);
  }
  let gap = 0;
  const marks = run.suggested ?? [];
  for (const [i, m] of marks.entries()) {
    if (!m.empty) continue;
    const a = Math.max(m.at, from);
    const b = Math.min(marks[i + 1]?.at ?? L, to);
    if (b > a) gap = Math.max(gap, b - a);
  }
  const teamCuts = cuts.filter((s) => s.shot.scene === 'team');
  const onTop = teamCuts.filter((s) => topAt(s.at).includes(s.shot.params.team)).length;
  const teams = new Set(cuts.filter((s) => s.shot.scene === 'team').map((s) => s.shot.params.team));
  const byReason = {};
  for (const s of cuts) {
    const k = s.why?.kind ?? s.why?.key ?? 'none';
    byReason[k] = (byReason[k] ?? 0) + 1;
  }
  return {
    minutes: min(to - from),
    stakes: timing(stakes, from, to),
    top_ten_rejections: timing(topTenRejections, from, to),
    cuts: cuts.length,
    cuts_per_minute: +(cuts.length / ((to - from) / 60_000)).toFixed(2),
    longest_shot_minutes: min(longest),
    longest_on_standings_minutes: min(longestStandings),
    teams_shown: teams.size,
    team_shots: teamCuts.length,
    team_shots_on_top_ten: teamCuts.length ? +(onTop / teamCuts.length).toFixed(2) : null,
    longest_gap_with_nothing_suggested_minutes: min(gap),
    cuts_by_reason: byReason,
  };
}

// Up to minute 180, or the end of a shorter contest: shots after the end
// (the closing show) do not count.
const BY_MS = Math.min(180 * 60_000, L);
const shownBy180 = new Set(
  shots.filter((s) => s.at >= 0 && s.at <= BY_MS && s.shot.scene === 'team').map((s) => s.shot.params.team),
);
const waits = run.high_waits ?? [];
const waited = waits.filter((w) => w.waited_ms !== null).map((w) => w.waited_ms).sort((a, b) => a - b);
console.log(
  JSON.stringify(
    {
      teams: TEAMS,
      freeze_from_minute: min(H),
      tenth_team_with_a_result_minute: min(tenthAt),
      whole: window(0, L),
      before_freeze: window(0, H),
      freeze_hour: window(H, L),
      last_ten_minutes: window(L - 10 * 60_000, L),
      appendix_v6_stakes_whole: timing(stakesV6, 0, L),
      appendix_v2_stakes_whole: timing(stakesV2, 0, L),
      teams_shown_by_minute_180: `${shownBy180.size} of ${TEAMS}`,
      high_story_waits: run.high_waits
        ? {
            count: waits.length,
            taken_after_wait: waited.length,
            dropped_while_waiting: waits.length - waited.length,
            waited_seconds: waited.length
              ? { p50: quantile(waited, 0.5) / 1000, max: waited.at(-1) / 1000 }
              : null,
          }
        : undefined,
    },
    null,
    2,
  ),
);
