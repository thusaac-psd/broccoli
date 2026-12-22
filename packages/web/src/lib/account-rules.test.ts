import assert from 'node:assert/strict';
import test from 'node:test';

import {
  isValidDisplayName,
  isValidPassword,
  isValidUsername,
} from './account-rules.ts';

test('a username is up to 32 letters, digits and underscores', () => {
  assert.ok(isValidUsername('a'.repeat(32)));
  assert.ok(!isValidUsername('a'.repeat(33)));
  assert.ok(!isValidUsername(''));
  assert.ok(!isValidUsername('team 1'));
});

test('a password is counted in bytes, as the server counts it', () => {
  assert.ok(!isValidPassword('1234567'));
  assert.ok(isValidPassword('12345678'));
  // Three characters of three bytes each.
  assert.ok(isValidPassword('密码好'));
  assert.ok(isValidPassword('é'.repeat(64)));
  assert.ok(!isValidPassword('é'.repeat(65)));
});

test('a display name is counted in characters, whatever their size', () => {
  assert.ok(isValidDisplayName('🌱'.repeat(64)));
  assert.ok(!isValidDisplayName('🌱'.repeat(65)));
  assert.ok(!isValidDisplayName('garbled \uFFFD'));
});
