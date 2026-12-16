import assert from 'node:assert/strict';
import { test } from 'node:test';

import { lookOf } from './look.ts';

/** A `side`×`side` sample painted by `paint`. */
const sample = (
  side: number,
  paint: (x: number, y: number) => [number, number, number, number],
) => {
  const data = new Uint8ClampedArray(side * side * 4);
  for (let y = 0; y < side; y++) {
    for (let x = 0; x < side; x++) {
      data.set(paint(x, y), (y * side + x) * 4);
    }
  }
  return data;
};

const ring = (x: number, y: number) => Math.hypot(x - 3.5, y - 3.5) < 3;

test('a logo on a ground of its own reads that ground', () => {
  const white = sample(8, (x, y) =>
    ring(x, y) ? [102, 8, 116, 255] : [255, 255, 255, 255],
  );
  assert.equal(lookOf(white, 8).ground, '#ffffff');
  const navy = sample(8, (x, y) =>
    ring(x, y) ? [255, 255, 255, 255] : [16, 32, 96, 255],
  );
  assert.equal(lookOf(navy, 8).ground, '#102060');
});

test('a logo cut out of its picture has no ground', () => {
  const cut = sample(8, (x, y) =>
    ring(x, y) ? [240, 240, 250, 255] : [0, 0, 0, 0],
  );
  const look = lookOf(cut, 8);
  assert.equal(look.ground, null);
  // Its luminance is its own, not its transparent surround's.
  assert.ok(look.luma > 0.9);
  assert.deepEqual(lookOf(new Uint8ClampedArray(0), 0), {
    luma: 0.5,
    ground: null,
  });
});
