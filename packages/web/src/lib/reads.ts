import type { ReadKey, Reads, SdkReadKey } from '@broccoli/web-sdk/live';

/** A form reads its record when it opens, and keeps that copy. */
const FORM = 'a form keeps the copy it opened with';

/**
 * Everything the web app reads, by how its query key starts, and what
 * changes it. A page that changed something says what it changed
 * (`useAnnounceChange`), and each read named here for it is read again. A
 * new query does not compile until it has its line.
 */
export const READS = {
  // Contests
  contest: {
    scope: ['contest'],
    changedBy: ['contests', 'participants'],
    heardOn: ['contest'],
  },
  'admin-contests': {
    changedBy: ['contest-list', 'contests', 'contest-problems', 'configs'],
  },
  'dashboard-contests': {
    changedBy: ['contest-list', 'contests', 'participants'],
  },
  'overview-contests': { changedBy: ['contest-list', 'contests'] },
  contests: { changedBy: ['contest-list', 'contests'] },
  'archive-contest-picker': { changedBy: ['contest-list', 'contests'] },
  'search-contests': {
    changedBy: ['contest-list', 'contests', 'participants'],
  },
  'ops-hold-contests': { changedBy: ['contest-list', 'contests'] },
  'contest-edit': { fixed: FORM },
  'contest-my-info': {
    scope: ['contest'],
    changedBy: ['contests', 'participants', 'disqualifications'],
  },
  'contest-spectate': {
    scope: ['contest'],
    changedBy: ['contests'],
    heardOn: ['contest'],
  },
  'contest-attendance': {
    scope: ['contest'],
    changedBy: ['participants', 'disqualifications'],
  },
  'contest-has-submissions': {
    scope: ['contest'],
    changedBy: ['submissions'],
  },
  'contest-submission-languages': {
    scope: ['contest'],
    changedBy: ['submissions'],
  },
  'submission-return-contest': { changedBy: ['contests', 'participants'] },
  'contest-problems': {
    scope: ['contest'],
    changedBy: [
      'contests',
      'contest-problems',
      'problem-list',
      'problems',
      'configs',
    ],
    heardOn: ['contest'],
  },
  'all-problems-for-contest': {
    scope: ['contest'],
    changedBy: ['contest-problems', 'problem-list', 'problems'],
  },
  'contest-attachments': {
    scope: ['contest'],
    changedBy: ['contest-attachments'],
  },
  'contest-report': {
    scope: ['contest'],
    changedBy: [
      'contests',
      'contest-problems',
      'participants',
      'disqualifications',
      'judgements',
    ],
    heardOn: ['submissions'],
  },
  'prewarm-status': { scope: ['contest'], changedBy: ['prewarm'] },
  integrity: {
    scope: ['contest'],
    changedBy: ['participants', 'disqualifications'],
  },

  // Who takes part
  'contest-participants': {
    scope: ['contest'],
    changedBy: ['participants', 'disqualifications', 'users'],
  },
  'contest-participant-batches': {
    scope: ['contest'],
    changedBy: ['participants'],
  },
  'contest-time-log': {
    scope: ['contest'],
    changedBy: ['contests', 'participants'],
  },
  'team-picture': { fixed: 'its key holds the hash of the picture' },

  // Clarifications
  'contest-clarifications': {
    scope: ['contest'],
    changedBy: ['clarifications', 'clarification-judges'],
    heardOn: ['clarifications'],
  },
  'contest-clarification-templates': {
    scope: ['contest'],
    changedBy: ['clarification-templates'],
  },
  'contest-clarification-judges': {
    scope: ['contest'],
    changedBy: ['clarification-judges', 'contest-problems', 'users'],
  },

  // Problems
  problem: {
    scope: ['problem'],
    changedBy: [
      'problems',
      'test-cases',
      'attachments',
      'contest-problems',
      'configs',
    ],
    // A contest that holds a problem tells of its corrections. The samples
    // and figures follow the problem's `updated_at`, which every one moves.
    heardOn: ['contest'],
  },
  problems: { changedBy: ['problem-list', 'problems'] },
  'admin-problems': {
    changedBy: [
      'problem-list',
      'problems',
      'contest-problems',
      'test-cases',
      'configs',
    ],
  },
  'overview-problems': { changedBy: ['problem-list', 'problems'] },
  'problem-edit': { fixed: FORM },
  'problem-preview': { scope: ['problem'], changedBy: ['problems'] },
  'problem-sample-contents': {
    scope: ['problem'],
    changedBy: ['problems', 'test-cases'],
  },
  'test-cases': { scope: ['problem'], changedBy: ['test-cases'] },
  'test-case-edit': { fixed: FORM },
  'problem-config-issues': {
    scope: ['problem'],
    changedBy: ['problems', 'test-cases', 'configs', 'plugins'],
  },
  attachments: { scope: ['problem'], changedBy: ['attachments'] },
  'additional-files': { scope: ['problem'], changedBy: ['attachments'] },
  'problem-package-formats': { changedBy: ['plugins'] },
  readiness: {
    changedBy: [
      'contests',
      'contest-problems',
      'problem-list',
      'problems',
      'test-cases',
      'attachments',
      'configs',
      'plugins',
    ],
  },

  // Submissions. `submissions` is told to those who may read every one, and
  // `submission` to its author.
  'submission-views/list/contest': {
    scope: ['contest'],
    changedBy: ['submissions', 'judgements', 'submission-visibility'],
    heardOn: ['submission', 'submissions'],
  },
  'submission-views/list/problem-recent': {
    scope: ['contest', 'problem'],
    changedBy: ['submissions', 'judgements', 'submission-visibility'],
    heardOn: ['submission'],
  },
  'submission-views/list/admin': {
    changedBy: ['submissions', 'judgements', 'submission-visibility'],
    heardOn: ['submissions'],
  },
  'submission-selection-matching': { changedBy: ['submissions', 'judgements'] },

  // Accounts
  'admin-users': { changedBy: ['users'] },
  'admin-user-detail': {
    scope: ['user'],
    changedBy: ['users', 'role-permissions'],
  },
  users: { changedBy: ['users'] },
  'admin-role-options': { changedBy: ['role-permissions'] },
  'admin-role-permissions': { changedBy: ['role-permissions'] },
  'admin-role-permissions-detail': { changedBy: ['role-permissions'] },
  'registration-status': { changedBy: ['registration'] },

  // Settings and plugins
  'config-list': { changedBy: ['configs', 'plugins'] },
  'config-cascade': { changedBy: ['configs', 'plugins'] },
  'config-form': { fixed: FORM },
  'plugin-enablement': { changedBy: ['configs', 'plugins'] },
  'admin-plugins': { changedBy: ['plugins', 'configs'], heardOn: ['plugins'] },
  'admin-plugin-detail': { changedBy: ['plugins', 'configs'] },
  'admin-plugin-upload-policy': {
    fixed: 'the server reads it from its configuration when it starts',
  },
  'admin-live-updates': { changedBy: ['live-updates'] },

  // Operations
  'admin-archives': { changedBy: ['archives'] },
  'alert-channels': { changedBy: ['alert-channels'] },
  'staff-alerts': { changedBy: ['holds', 'issues', 'dlq', 'workers'] },
  dlq: { changedBy: ['dlq'], heardOn: ['dlq'] },
  'ops/broadcast-sources': { changedBy: ['sources'] },
  'ops/client-issues': { changedBy: ['issues'], heardOn: ['ops.issues'] },
  'ops/client-issue-screenshot': { fixed: 'a report keeps its picture' },
  'ops/fleet': { changedBy: ['workers'] },
  'ops/logs': { fixed: 'a log only grows; its panel polls it' },
  'ops/queue': { changedBy: ['holds', 'judgements', 'dlq'] },
  'ops/system-errors': {
    // A rejudge is what clears one.
    changedBy: ['judgements'],
    heardOn: ['submissions'],
  },
  'system/overview': {
    changedBy: ['holds', 'issues', 'dlq', 'workers', 'sources'],
  },
  'system/queues': { changedBy: ['holds', 'judgements', 'dlq'] },
  'system/workers': { changedBy: ['workers'] },

  // Search
  'search-index': {
    changedBy: [
      'contest-list',
      'contests',
      'contest-problems',
      'problem-list',
      'problems',
      'participants',
    ],
  },
  'search-pinyin': { fixed: 'a table the build ships' },
} as const satisfies Reads;

declare module '@tanstack/react-query' {
  interface Register {
    queryKey: ReadKey<typeof READS> | SdkReadKey;
  }
}
