import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  highlightLog,
  type LogSegment,
  searchPattern,
  tokenizeLog,
} from './log-syntax.ts';

const LINE =
  '2026-12-12T03:04:05.123456Z  WARN judge{submission_id=42 lang="cpp"}: Sandbox busy box=3 took=1.5ms ok=false';

const kinds = (segments: LogSegment[]) =>
  segments.filter((s) => s.kind).map((s) => [s.kind, s.text]);

test('a line reads as its time, level, span, fields and values', () => {
  assert.deepEqual(kinds(tokenizeLog(LINE)), [
    ['time', '2026-12-12T03:04:05.123456Z'],
    ['level', 'WARN'],
    ['span', 'judge'],
    ['key', 'submission_id'],
    ['number', '42'],
    ['key', 'lang'],
    ['string', '"cpp"'],
    ['key', 'box'],
    ['number', '3'],
    ['key', 'took'],
    ['number', '1.5ms'],
    ['key', 'ok'],
    ['literal', 'false'],
  ]);
});

test('every character of a line is in exactly one segment, in order', () => {
  for (const text of [LINE, '', 'plain words only', '{"a":1}', 'x="unclosed']) {
    assert.equal(
      tokenizeLog(text)
        .map((s) => s.text)
        .join(''),
      text,
    );
  }
});

test('JSON in a field reads with its keys apart from its strings', () => {
  assert.deepEqual(
    kinds(tokenizeLog('body={"code":"QUEUE_UNAVAILABLE","retry":3}')),
    [
      ['key', 'body'],
      ['key', '"code"'],
      ['string', '"QUEUE_UNAVAILABLE"'],
      ['key', '"retry"'],
      ['number', '3'],
    ],
  );
});

test('only the line’s own level reads as a level', () => {
  const levels = tokenizeLog(
    '2026-12-12T03:04:05Z ERROR worker: saw ERROR from INFO box',
  ).filter((s) => s.kind === 'level');
  assert.deepEqual(
    levels.map((s) => s.text),
    ['ERROR'],
  );
});

test('digits inside an identifier or id are not a number', () => {
  assert.deepEqual(kinds(tokenizeLog('box3 7f3a00 lab-pc-07 v1.2.3')), []);
});

test('a search marks every match, ignoring case, across token edges', () => {
  const marked = highlightLog(LINE, searchPattern('  busy BOX=3 '));
  assert.equal(marked.map((s) => s.text).join(''), LINE);
  assert.deepEqual(
    marked.filter((s) => s.match).map((s) => [s.text, s.kind]),
    [
      ['busy ', undefined],
      ['box', 'key'],
      ['=', undefined],
      ['3', 'number'],
    ],
  );
  const twice = highlightLog('a.b a.b axb', searchPattern('a.b'));
  assert.deepEqual(
    twice.filter((s) => s.match).map((s) => s.text),
    ['a.b', 'a.b'],
    'the search is text, not a pattern',
  );
});

test('a search for nothing marks nothing', () => {
  assert.equal(searchPattern('   '), null);
  assert.deepEqual(highlightLog(LINE, null), tokenizeLog(LINE));
});

test('Chinese text matches as written', () => {
  const marked = highlightLog('判题机 忙碌 判题', searchPattern('判题'));
  assert.deepEqual(
    marked.filter((s) => s.match).map((s) => s.text),
    ['判题', '判题'],
  );
});
