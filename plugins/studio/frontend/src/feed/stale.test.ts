import assert from 'node:assert/strict';
import { test } from 'node:test';

import { given, notUpdatingFor, STALE_MS } from './stale.ts';

test('says the page is not updating only once a read is overdue', () => {
  const fresh = { okAt: 1_000, failed: null, dirtySince: null };
  // Live and nothing heard: an old answer is still the news.
  assert.equal(notUpdatingFor([fresh, fresh], true, 60_000, 0), null);
  // Live, a change heard and unread for longer than allowed.
  const behind = { ...fresh, dirtySince: 50_000 };
  assert.equal(notUpdatingFor([fresh, behind], true, 60_000, 0), 10_000);
  assert.equal(
    notUpdatingFor([fresh, behind], true, 50_000 + STALE_MS - 1, 0),
    null,
  );
  // A failing read ages from its last answer, stream or not.
  const failing = { ...fresh, failed: 0 };
  assert.equal(notUpdatingFor([fresh, failing], true, 13_000, 0), 12_000);
  // Polling: every read is as old as its last answer.
  assert.equal(notUpdatingFor([fresh], false, 3_000, 0), null);
  assert.equal(notUpdatingFor([fresh], false, 7_000, 0), 6_000);
  // Never answered: as old as the page.
  const never = { okAt: null, failed: 0, dirtySince: null };
  assert.equal(notUpdatingFor([never], false, 9_000, 2_000), 7_000);
});

test('runs the server gives this page none of leave it current', () => {
  const read = { okAt: 1_000, failed: null, dirtySince: null };
  const refused = { okAt: null, failed: 403, dirtySince: 2_000 };
  assert.equal(
    notUpdatingFor([read, ...given(refused)], true, 60_000, 0),
    null,
  );
  // Not read yet: nothing to call old.
  assert.deepEqual(given({ okAt: null, failed: null, dirtySince: null }), []);
  // A read that fails for any other reason still counts.
  const failing = { okAt: null, failed: 500, dirtySince: null };
  assert.equal(
    notUpdatingFor([read, ...given(failing)], true, 60_000, 0),
    60_000,
  );
});
