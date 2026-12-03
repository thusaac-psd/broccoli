import assert from 'node:assert/strict';
import { describe, it } from 'node:test';

import {
  type ApiEntry,
  contestOffset,
  contestSpan,
  devicesOf,
  pageRows,
  summarizeClient,
} from './timeline-model.ts';

const T = (minute: number) =>
  new Date(Date.UTC(2026, 11, 1, 9, minute)).toISOString();

const submission = (id: number, minute: number, user_id = 7): ApiEntry => ({
  type: 'submission',
  user_id,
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
});

const contest = { start: T(0), end: T(300) };

const shape = (rows: ReturnType<typeof pageRows>) =>
  rows.map((r) =>
    r.kind === 'marker' ? r.marker : `${r.entry.id}:${r.person}`,
  );

describe('pageRows', () => {
  it('places the start and end among a whole timeline on one page', () => {
    const rows = pageRows(
      [submission(1, -5), submission(2, 10, 8), submission(3, 400)],
      [7, 8],
      { previousAt: null, last: true },
      contest,
    );
    assert.deepEqual(shape(rows), ['1:0', 'start', '2:1', 'end', '3:0']);
  });

  it('shows a moment only on the page holding the first entry after it', () => {
    // Page 1 ends before the start: the start opens page 2.
    const first = pageRows(
      [submission(1, -20), submission(2, -10)],
      [7],
      { previousAt: null, last: false },
      contest,
    );
    assert.deepEqual(shape(first), ['1:0', '2:0']);
    const second = pageRows(
      [submission(3, 5)],
      [7],
      { previousAt: T(-10), last: false },
      contest,
    );
    assert.deepEqual(shape(second), ['start', '3:0']);
    // A later page whose previous entry is past the start does not repeat it.
    const third = pageRows(
      [submission(4, 50)],
      [7],
      { previousAt: T(5), last: false },
      contest,
    );
    assert.deepEqual(shape(third), ['4:0']);
  });

  it('ends the last page with the moments after every entry', () => {
    const rows = pageRows(
      [submission(1, 10)],
      [7],
      { previousAt: T(5), last: true },
      contest,
    );
    assert.deepEqual(shape(rows), ['1:0', 'end']);
    assert.deepEqual(
      shape(pageRows([], [7], { previousAt: null, last: true }, contest)),
      ['start', 'end'],
    );
  });
});

describe('devicesOf', () => {
  it('marks whose each device is', () => {
    const device = {
      number: 1,
      session_id: 1,
      via: null,
      user_agent: null,
      signed_in_at: null,
      ended_at: null,
      ended_how: null,
      addresses: [],
      submissions: 0,
    };
    assert.deepEqual(
      devicesOf([[device], [device]]).map((d) => d.person),
      [0, 1],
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

describe('contestSpan', () => {
  const contest = {
    start_time: T(0),
    timeline: { ends_at: T(30), closes_at: T(33), paused_since: null },
  };

  it('ends at the close', () => {
    assert.deepEqual(contestSpan(contest, Date.parse(T(10))), {
      start: T(0),
      end: T(33),
    });
  });

  it('counts a pause still going until now', () => {
    const paused = {
      ...contest,
      timeline: { ...contest.timeline, paused_since: T(20) },
    };
    assert.equal(contestSpan(paused, Date.parse(T(25))).end, T(38));
  });
});
