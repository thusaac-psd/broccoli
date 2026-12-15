import assert from 'node:assert/strict';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { test } from 'node:test';

// Every view reads changing data through `useLiveQuery`: live by default,
// polling only as its fallback or, for data that moves with time, with a
// stated `pollOnly`. So no view sets a query's `refetchInterval` or calls
// `pollInterval` itself; only the live library and the poll rule do.

const ROOT = join(import.meta.dirname, '..');

/** Where polling is implemented, not used. */
const OWNERS = [
  'packages/web-sdk/src/live/',
  'packages/web-sdk/src/hooks/poll.ts',
];

/**
 * Files that still poll directly, each moving to `useLiveQuery`. The list
 * only shrinks: a file here that no longer polls directly fails too.
 */
const NOT_MOVED_YET = new Set([
  'packages/web-sdk/src/hooks/use-server-table.ts',
  'packages/web-sdk/src/submission/use-test-case-page.ts',
  'packages/web/src/features/clarification/hooks/use-clarifications.ts',
  'packages/web/src/features/contest/hooks/use-contest-info.ts',
  'packages/web/src/features/contest/hooks/use-contest-prewarm.ts',
  'packages/web/src/features/contest/hooks/use-contest-problems.ts',
  'packages/web/src/features/dlq/hooks/useDlqList.ts',
  'packages/web/src/features/dlq/hooks/useDlqStats.ts',
  'packages/web/src/features/ops/components/BroadcastPanel.tsx',
  'packages/web/src/features/ops/components/ContestantIssuesPanel.tsx',
  'packages/web/src/features/ops/components/LogsPanel.tsx',
  'packages/web/src/features/ops/components/OpsWatch.tsx',
  'packages/web/src/features/ops/components/QueuePanel.tsx',
  'packages/web/src/features/ops/components/SystemErrorsPanel.tsx',
  'packages/web/src/features/ops/components/WorkersPanel.tsx',
  'packages/web/src/features/problem/components/ProblemView.tsx',
  'packages/web/src/features/problem/hooks/use-supported-languages.ts',
  'packages/web/src/features/submission/components/AllSubmissions.tsx',
  'packages/web/src/features/submission/components/ContestSubmissions.tsx',
  'packages/web/src/features/submission/hooks/use-submission-detail.ts',
  'packages/web/src/features/system/hooks/useSystemOverview.ts',
  'packages/web/src/routes/admin_.plugins.tsx',
  'packages/web/src/routes/public.contests.$contestId.ranking.tsx',
  'plugins/balloons/frontend/src/BalloonsNavItem.tsx',
  'plugins/balloons/frontend/src/BalloonsPage.tsx',
  'plugins/codelink-bracket/frontend/src/MatchSheet.tsx',
  'plugins/codelink-bracket/frontend/src/hooks/useBracket.ts',
  'plugins/codelink-bracket/frontend/src/hooks/useContestData.ts',
  'plugins/codelink-qualifier/frontend/src/useCodelinkQuery.ts',
  'plugins/cooldown/frontend/src/CooldownStatus.tsx',
  'plugins/dolos/frontend/src/SimilarityPage.tsx',
  'plugins/icpc/frontend/src/IcpcScoreboard.tsx',
  'plugins/ioi/frontend/src/IoiScoreboard.tsx',
  'plugins/ioi/frontend/src/TokenPanel.tsx',
  'plugins/print/frontend/src/components/MyPrintsPanel.tsx',
  'plugins/print/frontend/src/components/StationsPanel.tsx',
  'plugins/studio/frontend/src/console/ShowLog.tsx',
  'plugins/studio/frontend/src/console/StudioConsole.tsx',
  'plugins/studio/frontend/src/setup/BroadcastSetup.tsx',
  'plugins/studio/frontend/src/setup/Recording.tsx',
  'plugins/studio/frontend/src/setup/TeamFeeds.tsx',
  'plugins/studio/frontend/src/setup/TeamMachines.tsx',
]);

function sources(dir: string, out: string[] = []): string[] {
  let entries: string[];
  try {
    entries = readdirSync(dir);
  } catch {
    return out;
  }
  for (const name of entries) {
    if (name === 'node_modules' || name === 'dist') continue;
    const path = join(dir, name);
    if (statSync(path).isDirectory()) sources(path, out);
    else if (/\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name)) {
      out.push(path);
    }
  }
  return out;
}

/** The code of `text`, without its comments. */
function code(text: string): string {
  return text.replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
}

const DIRECT_POLL = /\brefetchInterval\b|\bpollInterval\b/;

test('views poll only through useLiveQuery', () => {
  const roots = [
    join(ROOT, 'packages/web/src'),
    join(ROOT, 'packages/web-sdk/src'),
    ...readdirSync(join(ROOT, 'plugins')).map((plugin) =>
      join(ROOT, 'plugins', plugin, 'frontend/src'),
    ),
  ];
  const polling = new Set<string>();
  for (const root of roots) {
    for (const file of sources(root)) {
      const path = relative(ROOT, file).split('\\').join('/');
      if (OWNERS.some((owner) => path.startsWith(owner))) continue;
      if (DIRECT_POLL.test(code(readFileSync(file, 'utf8')))) polling.add(path);
    }
  }
  const unlisted = [...polling].filter((path) => !NOT_MOVED_YET.has(path));
  assert.deepEqual(
    unlisted,
    [],
    'Read changing data with useLiveQuery from @broccoli/web-sdk/live (live: { channel, topics } or { pollOnly: "<why>" }), not refetchInterval or pollInterval.',
  );
  const moved = [...NOT_MOVED_YET].filter((path) => !polling.has(path));
  assert.deepEqual(
    moved,
    [],
    'These files no longer poll directly: remove them from NOT_MOVED_YET.',
  );
});
