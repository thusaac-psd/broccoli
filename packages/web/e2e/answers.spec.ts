import { expect, test } from '@playwright/test';

import { wrongAnswer } from './answers';

const registration = (body: unknown, status = 200) =>
  wrongAnswer('GET', '/auth/registration', status, () => body);

test('a mocked answer is held to what the server answers', () => {
  expect(registration({ open: true })).toEqual([]);
  expect(registration({}).join()).toContain('must have required property');
  expect(registration({ open: true, extra: 1 }).join()).toContain(
    'must NOT have additional properties',
  );
  expect(registration({ open: true }, 201).join()).toContain('answers 200');
});

test('an answer the document does not describe as JSON passes unread', () => {
  const unread = () => {
    throw new Error('read');
  };
  // A plugin's own route, and a proxy's error page.
  expect(wrongAnswer('GET', '/p/some/api/x', 200, unread)).toEqual([]);
  expect(wrongAnswer('GET', '/contests/1', 502, unread)).toEqual([]);
});
