// The run on one page, in scorecard v7's rows and then the rows only a run
// through the real server has.
//   node summary.mjs <scorecard.json> <extras.json> <gaps.txt>
import { readFileSync } from 'node:fs';

const [scorePath, extrasPath, gapsPath] = process.argv.slice(2);
const sc = JSON.parse(readFileSync(scorePath, 'utf8'));
const ex = JSON.parse(readFileSync(extrasPath, 'utf8'));
const gaps = readFileSync(gapsPath, 'utf8').trim().split('\n');
const w = sc.whole;
const s = w.stakes;
const f = sc.freeze_hour;
const pct = (x) => (x === null ? 'n/a' : `${Math.round(x * 100)}%`);
const sec = (x) => (x === null ? 'n/a' : `${+x.toFixed(1)} s`);
const o = ex.overlay;
const rows = [
  ['Stakes (first solves and top-ten accepts)', s.verdicts],
  ['On air within 5 s', s.on_air_within_5s],
  ['On air within 30 s', s.on_air_within_30s],
  ['On air at the verdict', s.on_air_at_verdict],
  ['Not on air within 5 min', s.verdict_to_air_seconds.not_within_5_min],
  ['Verdict to air p50 / p90', `${sec(s.verdict_to_air_seconds.p50)} / ${sec(s.verdict_to_air_seconds.p90)}`],
  ['Cuts, a minute', w.cuts_per_minute],
  ['Teams shown by minute 180 (or the end)', sc.teams_shown_by_minute_180],
  ['Teams shown, whole contest', w.teams_shown],
  ['Team shots on a top-ten team', pct(w.team_shots_on_top_ten)],
  ['Freeze hour: teams shown / on the top ten', `${f.teams_shown} / ${pct(f.team_shots_on_top_ten)}`],
  [
    `Appendix, v6 stakes (${sc.appendix_v6_stakes_whole.verdicts}): within 5 s / 30 s`,
    `${sc.appendix_v6_stakes_whole.on_air_within_5s} / ${sc.appendix_v6_stakes_whole.on_air_within_30s}`,
  ],
];
const extra = [
  ['Cuts to an unshowable team', ex.cuts_to_unshowable_team],
  ['Show log by action', Object.entries(ex.show_log_by_action).map(([k, v]) => `${k} ${v}`).join(', ')],
  ['Auto lapsed (contest minute)', ex.auto_lapsed_at_minute.length ? ex.auto_lapsed_at_minute.join(', ') : 'never'],
  [
    'Auto switches the console showed after 3 s',
    ex.auto_switches === null
      ? 'not measured'
      : ex.auto_switches_shown_after_3s.length
        ? ex.auto_switches_shown_after_3s
            .map((x) => `${x.action} at minute ${x.minute}: ${x.seconds === null ? 'never shown' : `${x.seconds} s`}`)
            .join(', ')
        : `none of ${ex.auto_switches}`,
  ],
  ['Moves drawn by the overlay', `${o.drawn} of ${o.moves_on_air}, move to drawn p50 ${sec(o.move_to_drawn_seconds.p50)}, p90 ${sec(o.move_to_drawn_seconds.p90)}`],
  ['Stakes drawn within 5 s / 30 s', `${o.stakes_drawn_within_5s} / ${o.stakes_drawn_within_30s} of ${o.stakes}`],
  ['Verdict to drawn p50 / p90', `${sec(o.verdict_to_drawn_seconds.p50)} / ${sec(o.verdict_to_drawn_seconds.p90)}`],
  ...gaps.map((line) => {
    const [name, ...rest] = line.split(/(?<=reads|posts|reports|waiting)\s/);
    return [`Gaps: ${name}`, rest.join(' ')];
  }),
];
const table = (xs) => ['| Measure | Run |', '|---|---|', ...xs.map(([k, v]) => `| ${k} | ${v} |`)].join('\n');
console.log(`# Soak, ${sc.teams} teams, ${ex.covered_minutes} contest minutes covered

The show log's moves are scored with scorecard v7's rules; the overlay rows time what the program overlay drew.

${table(rows)}

## Only through the real server

${table(extra)}
`);
