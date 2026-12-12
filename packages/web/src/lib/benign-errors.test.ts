import assert from 'node:assert/strict';
import { test } from 'node:test';

import { classifyRejection, classifyWindowError } from './benign-errors.ts';

function thrown(message: string, stack: string): Error {
  const error = new Error(message);
  error.stack = stack;
  return error;
}

test('the ResizeObserver loop notice is ignored, in both wordings', () => {
  assert.equal(
    classifyWindowError({
      message: 'ResizeObserver loop completed with undelivered notifications.',
      error: null,
    }),
    'ignore',
  );
  assert.equal(
    classifyWindowError({
      message: 'ResizeObserver loop limit exceeded',
      error: null,
    }),
    'ignore',
  );
});

test('an error only mentioning ResizeObserver stays a crash', () => {
  assert.equal(
    classifyWindowError({
      message:
        "TypeError: Cannot read properties of null (reading 'ResizeObserver')",
      error: new TypeError('x'),
      filename: 'https://judge.example/assets/app.js',
      lineno: 3,
    }),
    'crash',
  );
  assert.equal(
    classifyWindowError({
      message: 'ResizeObserver loop completed with undelivered notifications.',
      error: new Error('thrown by app code with the same text'),
    }),
    'crash',
    'a real Error object with that text is the app throwing it',
  );
  assert.equal(
    classifyWindowError({
      message:
        'ResizeObserver loop completed with undelivered notifications. extra',
      error: null,
    }),
    'crash',
  );
});

test('an opaque cross-origin script error is minor, not a crash', () => {
  assert.equal(
    classifyWindowError({ message: 'Script error.', error: null, lineno: 0 }),
    'minor',
  );
  assert.equal(
    classifyWindowError({ message: 'Script error.', filename: '' }),
    'minor',
  );
});

test('a "Script error." with details is a crash', () => {
  assert.equal(
    classifyWindowError({
      message: 'Script error.',
      filename: 'https://judge.example/assets/app.js',
      lineno: 10,
      error: null,
    }),
    'crash',
  );
});

test('an error thrown by an extension is minor', () => {
  assert.equal(
    classifyWindowError({
      message: 'Uncaught TypeError: x is undefined',
      filename: 'chrome-extension://abcdef/content.js',
      lineno: 1,
      error: new TypeError('x is undefined'),
    }),
    'minor',
  );
  assert.equal(
    classifyWindowError({
      message: 'TypeError: x is undefined',
      error: thrown(
        'x is undefined',
        'TypeError: x is undefined\n    at hook (chrome-extension://abcdef/inject.js:4:11)\n    at https://judge.example/assets/app.js:1:2',
      ),
    }),
    'minor',
  );
  assert.equal(
    classifyRejection(
      thrown(
        'nope',
        'f@moz-extension://1234/content.js:1:5\n@https://judge.example/a.js:2:3',
      ),
    ),
    'minor',
  );
  assert.equal(
    classifyRejection(thrown('nope', 'f@webkit-masked-url://hidden/:1:5')),
    'minor',
  );
});

test('the app crashing under an extension frame further down stays a crash', () => {
  assert.equal(
    classifyWindowError({
      message: 'TypeError: a is null',
      filename: 'https://judge.example/assets/app.js',
      lineno: 7,
      error: thrown(
        'a is null',
        'TypeError: a is null\n    at onClick (https://judge.example/assets/app.js:7:9)\n    at wrapped (chrome-extension://abcdef/inject.js:4:11)',
      ),
    }),
    'crash',
  );
});

test('a request the app cancelled is minor; a timeout and other rejections are crashes', () => {
  const abort = new Error('signal is aborted without reason');
  abort.name = 'AbortError';
  assert.equal(classifyRejection(abort), 'minor');
  assert.equal(classifyRejection({ name: 'AbortError' }), 'minor');

  const timeout = new Error('signal timed out');
  timeout.name = 'TimeoutError';
  assert.equal(classifyRejection(timeout), 'crash');
  assert.equal(classifyRejection(new TypeError('Failed to fetch')), 'crash');
  assert.equal(classifyRejection('a string'), 'crash');
  assert.equal(classifyRejection(undefined), 'crash');
  assert.equal(classifyRejection(null), 'crash');
});
