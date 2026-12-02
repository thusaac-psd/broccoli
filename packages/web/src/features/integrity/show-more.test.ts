import assert from 'node:assert/strict';
import { describe, it } from 'node:test';

import { shownCount } from './show-more.ts';

describe('shownCount', () => {
  it('shows the first page and hides the rest of a long list', () => {
    assert.equal(shownCount(500, 25, 5), 25);
  });

  it('shows everything when only a few would stay hidden', () => {
    assert.equal(shownCount(29, 25, 5), 29);
    assert.equal(shownCount(31, 25, 5), 25);
    assert.equal(shownCount(3, 25, 5), 3);
  });
});
