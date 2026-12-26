import assert from 'node:assert/strict';
import { test } from 'node:test';

import { codeBoxes, editCodeBox, insertCode } from './device-code.ts';

const EMPTY = codeBoxes('');
const FULL = codeBoxes('ABCD-1234');
const text = (chars: readonly string[]) =>
  chars.map((char) => char || '.').join('');

test('a whole code fills every box, whichever one it is pasted into', () => {
  for (const index of [0, 3, 7]) {
    const boxes = insertCode(EMPTY, index, ' abcd-1234\n');
    assert.equal(text(boxes!.chars), 'ABCD1234');
    assert.equal(boxes!.focus, 7);
  }
});

test('part of a code fills on from the box it is pasted into', () => {
  const boxes = insertCode(codeBoxes('ABCD'), 4, '12');
  assert.equal(text(boxes!.chars), 'ABCD12..');
  assert.equal(boxes!.focus, 6);
});

test('text no code can hold changes nothing', () => {
  assert.equal(insertCode(FULL, 2, ' - '), null);
  assert.equal(editCodeBox(FULL, 2, '-'), null);
});

test('a box emptied by the keyboard is cleared, and keeps the focus', () => {
  const boxes = editCodeBox(FULL, 2, '');
  assert.equal(text(boxes!.chars), 'AB.D1234');
  assert.equal(boxes!.focus, 2);
});

test('typing in a filled box replaces its character, on either side of it', () => {
  assert.equal(text(editCodeBox(FULL, 2, 'CX')!.chars), 'ABXD1234');
  assert.equal(text(editCodeBox(FULL, 2, 'xC')!.chars), 'ABXD1234');
});
