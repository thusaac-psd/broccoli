import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { ScoreboardPageQuery } from './scoreboard-paging.ts';
import { allScoreboardRows } from './scoreboard-rows.ts';

interface Body {
  rows: number[];
  pagination: { total_pages: number };
  list_version: string;
}

/** A board of `rows` served 200 to a page, as version `version`. */
function serve(boards: () => { rows: number[]; version: string }) {
  const asked: ScoreboardPageQuery[] = [];
  const fetchPage = async (query: ScoreboardPageQuery): Promise<Body> => {
    asked.push(query);
    const { rows, version } = boards();
    const { page } = query;
    return {
      rows: rows.slice((page - 1) * 200, page * 200),
      pagination: { total_pages: Math.ceil(rows.length / 200) },
      list_version: version,
    };
  };
  return { asked, fetchPage };
}

const range = (n: number) => Array.from({ length: n }, (_, i) => i);

test('every page of a board is read in order', async () => {
  const { asked, fetchPage } = serve(() => ({
    rows: range(450),
    version: 'a',
  }));
  const { rows } = await allScoreboardRows(fetchPage, (b) => b.rows);
  assert.deepEqual(rows, range(450));
  assert.equal(asked.length, 3);
});

test('an empty board is one request', async () => {
  const { asked, fetchPage } = serve(() => ({ rows: [], version: 'a' }));
  const { rows } = await allScoreboardRows(fetchPage, (b) => b.rows);
  assert.deepEqual(rows, []);
  assert.equal(asked.length, 1);
});

test('a board that changes while it is read is read again from the start', async () => {
  let calls = 0;
  const { fetchPage } = serve(() => {
    calls += 1;
    // The second page of the first pass sees a new board.
    return calls < 2
      ? { rows: range(300), version: 'a' }
      : { rows: range(300).reverse(), version: 'b' };
  });
  const { rows } = await allScoreboardRows(fetchPage, (b) => b.rows);
  assert.deepEqual(rows, range(300).reverse());
});

test('a board that never holds still is refused rather than mixed', async () => {
  let calls = 0;
  const { fetchPage } = serve(() => ({
    rows: range(300),
    version: String(calls++),
  }));
  await assert.rejects(allScoreboardRows(fetchPage, (b) => b.rows));
});
