import assert from 'node:assert/strict';
import { describe, it } from 'node:test';

import {
  commonAddresses,
  type ContestantActivity,
  contestOffset,
  devicesOf,
  mergeTimeline,
  sharedSolves,
  summarizeClient,
  visibleEntries,
} from './timeline-model.ts';

const T = (minute: number) =>
  new Date(Date.UTC(2026, 11, 1, 9, minute)).toISOString();

function activity(
  overrides: Partial<ContestantActivity> = {},
): ContestantActivity {
  return {
    contest_id: 1,
    user: {
      id: 7,
      username: 'alice',
      display_name: 'Alice',
      is_deleted: false,
      is_participant: true,
    },
    window_from: T(-60),
    window_to: T(360),
    events: [],
    submissions: [],
    questions: [],
    truncated: false,
    flags: [],
    people: [],
    ...overrides,
  };
}

const submission = (
  id: number,
  minute: number,
  extra: Partial<ContestantActivity['submissions'][number]> = {},
) => ({
  id,
  problem_id: 1,
  problem_label: 'A',
  problem_title: 'Apples',
  language: 'cpp',
  status: 'Judged',
  verdict: 'WrongAnswer',
  score: null,
  client_addr: '10.0.0.5',
  session_id: 1,
  at: T(minute),
  ...extra,
});

describe('devicesOf', () => {
  it('names each session once with how it signed in, where it was and how it ended', () => {
    const a = activity({
      events: [
        {
          id: 1,
          kind: 'signed_in',
          session_id: 1,
          via: 'password',
          client_addr: '10.0.0.5',
          user_agent: 'Mozilla/5.0 (Windows NT 10.0) Chrome/131.0 Safari/537',
          at: T(-5),
        },
        {
          id: 2,
          kind: 'address_changed',
          session_id: 1,
          via: null,
          client_addr: '10.0.0.9',
          user_agent: null,
          at: T(30),
        },
        {
          id: 3,
          kind: 'sign_in_failed',
          session_id: null,
          via: null,
          client_addr: '203.0.113.1',
          user_agent: null,
          at: T(40),
        },
        {
          id: 4,
          kind: 'signed_out',
          session_id: 1,
          via: null,
          client_addr: '10.0.0.9',
          user_agent: null,
          at: T(200),
        },
      ],
      submissions: [submission(10, 20), submission(11, 25, { session_id: 2 })],
    });
    const devices = devicesOf(a, 0);
    assert.equal(devices.length, 2);
    const [laptop, cli] = devices;
    assert.equal(laptop.number, 1);
    assert.equal(laptop.via, 'password');
    assert.deepEqual(laptop.addresses, ['10.0.0.5', '10.0.0.9']);
    assert.equal(laptop.submissions, 1);
    assert.deepEqual(laptop.ended, {
      at: new Date(T(200)).getTime(),
      how: 'signed_out',
    });
    // A session that signed in before the window still shows, by its work.
    assert.equal(cli.number, 2);
    assert.equal(cli.signedInAt, null);
    assert.equal(cli.submissions, 1);
  });
});

describe('mergeTimeline', () => {
  it('orders two people and the contest markers by time', () => {
    const a = activity({ submissions: [submission(1, 30)] });
    const b = activity({ submissions: [submission(2, 10)] });
    const merged = mergeTimeline([a, b], { start: T(0), end: T(300) });
    assert.deepEqual(
      merged.map((e) =>
        e.type === 'marker' ? e.marker : `${e.type}:${e.person}`,
      ),
      ['start', 'submission:1', 'submission:0', 'end'],
    );
  });

  it('keeps the markers when filtering, and narrows to one address', () => {
    const a = activity({
      submissions: [
        submission(1, 30),
        submission(2, 40, { client_addr: '198.51.100.2' }),
      ],
      questions: [{ id: 5, excerpt: 'Is n ≥ 1?', at: T(35) }],
    });
    const merged = mergeTimeline([a], { start: T(0), end: T(300) });
    const shown = visibleEntries(
      merged,
      new Set(['submissions'] as const),
      '198.51.100.2',
    );
    assert.deepEqual(
      shown.map((e) => e.type),
      ['marker', 'submission', 'marker'],
    );
  });
});

describe('comparing two contestants', () => {
  it('finds the addresses both used', () => {
    const a = activity({
      submissions: [submission(1, 1), submission(2, 2, { client_addr: 'x' })],
    });
    const b = activity({
      submissions: [submission(3, 3, { client_addr: 'x' })],
    });
    assert.deepEqual(commonAddresses(a, b), ['x']);
  });

  it('lists the problems both solved, closest in time first', () => {
    const a = activity({
      submissions: [
        submission(1, 10, { verdict: 'Accepted' }),
        submission(2, 50, {
          verdict: 'Accepted',
          problem_id: 2,
          problem_label: 'B',
        }),
      ],
    });
    const b = activity({
      submissions: [
        submission(3, 90, { verdict: 'Accepted' }),
        submission(4, 52, {
          verdict: 'Accepted',
          problem_id: 2,
          problem_label: 'B',
        }),
        submission(5, 40, { verdict: 'WrongAnswer', problem_id: 2 }),
      ],
    });
    const solves = sharedSolves(a, b);
    assert.deepEqual(
      solves.map((s) => [s.label, s.gap / 60_000]),
      [
        ['B', 2],
        ['A', 80],
      ],
    );
  });
});

describe('contestOffset', () => {
  it('reads as a signed clock from the start', () => {
    assert.equal(contestOffset(3_909_000), '+1:05:09');
    assert.equal(contestOffset(-720_000), '−0:12:00');
    assert.equal(contestOffset(0), '+0:00:00');
  });
});

describe('summarizeClient', () => {
  it('tells the CLI, browsers and systems apart', () => {
    assert.deepEqual(summarizeClient('broccoli-cli/0.1.0'), {
      kind: 'cli',
      name: 'broccoli-cli',
      version: '0.1.0',
      os: null,
    });
    assert.deepEqual(
      summarizeClient(
        'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.4 Safari/605.1.15',
      ),
      { kind: 'browser', name: 'Safari', version: '17', os: 'macOS' },
    );
    assert.deepEqual(
      summarizeClient(
        'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0',
      ),
      { kind: 'browser', name: 'Edge', version: '131', os: 'Windows' },
    );
    assert.deepEqual(
      summarizeClient(
        'Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0',
      ),
      { kind: 'browser', name: 'Firefox', version: '133', os: 'Linux' },
    );
    assert.equal(summarizeClient(null).kind, 'unknown');
  });
});
