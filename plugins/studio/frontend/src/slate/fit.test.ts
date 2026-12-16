import assert from 'node:assert/strict';
import { test } from 'node:test';

import { fitText, FLOOR, roleSize, SCALE } from './fit.ts';

/** A text of `chars` characters that wraps in a box `w` by `h`, each glyph
    one size wide, lines 1.2 sizes tall: a stand-in for the browser. */
const box =
  (chars: number, w: number, h: number) =>
  (size: number): boolean => {
    const perLine = Math.max(1, Math.floor(w / size));
    const lines = Math.ceil(chars / perLine);
    return lines * size * 1.2 <= h;
  };

test('a text that fits keeps its role size', () => {
  assert.deepEqual(fitText(box(10, 1800, 200), 144, 200), {
    size: 144,
    clamp: null,
  });
});

test('a long title shrinks to the largest size that fits', () => {
  // 40 Han characters in a 1728 x 216 block.
  const fits = box(40, 1728, 216);
  const fitted = fitText(fits, 144, 216);
  assert.equal(fitted.clamp, null);
  assert.ok(fits(fitted.size));
  assert.ok(!fits(fitted.size + 1));
  assert.ok(fitted.size < 144 && fitted.size >= FLOOR);
});

test('text that does not fit at the floor is cut to the lines that show', () => {
  const fitted = fitText(box(2000, 600, 120), 72, 120);
  assert.deepEqual(fitted, { size: FLOOR, clamp: 3 });
  // A block shorter than a line still shows one.
  assert.equal(fitText(box(2000, 600, 10), 72, 10).clamp, 1);
});

test('a role steps up to two sizes up or down, within the scale', () => {
  assert.equal(roleSize('body', 2), 72);
  assert.equal(roleSize('title', -2), 36);
  assert.equal(roleSize('small', 2), 48);
  assert.equal(roleSize('title'), 72);
  assert.equal(roleSize('title', 1), 144);
  assert.equal(roleSize('title', -1), 48);
  assert.equal(roleSize('display', 1), 216);
  assert.equal(roleSize('display', 2), SCALE[SCALE.length - 1]);
  assert.equal(roleSize('small', -1), SCALE[0]);
});
