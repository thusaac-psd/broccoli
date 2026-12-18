import assert from 'node:assert/strict';
import { test } from 'node:test';

import { noticeKey } from './notice.ts';

test('contestants are told what is recorded, or that feeds go live only', () => {
  assert.equal(
    noticeKey({ capture: true, mode: 'both' }),
    'studio.notice.both',
  );
  assert.equal(
    noticeKey({ capture: false, mode: 'screens' }),
    'studio.notice.screens',
  );
  assert.equal(
    noticeKey({ capture: true, mode: 'webcams' }),
    'studio.notice.webcams',
  );
  assert.equal(
    noticeKey({ capture: true, mode: 'replays' }),
    'studio.notice.replays',
  );
  assert.equal(noticeKey({ capture: true, mode: 'off' }), 'studio.notice.live');
  assert.equal(noticeKey({ capture: false, mode: 'off' }), null);
});
