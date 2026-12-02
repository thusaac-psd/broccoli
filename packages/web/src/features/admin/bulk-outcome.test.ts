import assert from 'node:assert/strict';
import { test } from 'node:test';

import { keptLine, keptRecords } from './bulk-outcome.ts';

test('each kept record is named and says why', () => {
  const kept = keptRecords(
    {
      done: [1],
      refused: [
        { id: 2, code: 'CONFLICT', message: 'in a contest' },
        { id: 9, code: 'NOT_FOUND', message: 'gone' },
      ],
    },
    (id) => (id === 2 ? 'Two Sum' : `#${id}`),
    (code) => (code === 'CONFLICT' ? 'part of a contest' : 'already deleted'),
  );
  assert.equal(
    keptLine(
      kept,
      (k) => `${k.name} (${k.reason})`,
      (items) => new Intl.ListFormat('en').format(items),
    ),
    'Two Sum (part of a contest) and #9 (already deleted)',
  );
});
