import assert from 'node:assert/strict';
import { test } from 'node:test';

import { clipLabel, isTextEntry, LABEL_CHARS } from './click-steps.ts';

test('a control name is one line, clipped', () => {
  assert.equal(clipLabel('  Submit\n   code  '), 'Submit code');
  assert.equal(clipLabel(null), '');
  const long = clipLabel('x'.repeat(LABEL_CHARS + 10));
  assert.equal(long.length, LABEL_CHARS);
  assert.ok(long.endsWith('…'));
});

test('a click lands in text entry for fields, never for choices', () => {
  assert.ok(
    isTextEntry('INPUT', null, null, false),
    'an input is text by default',
  );
  assert.ok(isTextEntry('INPUT', null, 'password', false));
  assert.ok(isTextEntry('INPUT', null, 'search', false));
  assert.ok(isTextEntry('TEXTAREA', null, null, false));
  assert.ok(isTextEntry('DIV', null, null, true), 'contenteditable');
  assert.ok(isTextEntry('DIV', 'textbox', null, false));
  assert.ok(!isTextEntry('INPUT', null, 'checkbox', false));
  assert.ok(!isTextEntry('INPUT', null, 'submit', false));
  assert.ok(!isTextEntry('BUTTON', null, null, false));
  assert.ok(!isTextEntry('A', 'tab', null, false));
});
