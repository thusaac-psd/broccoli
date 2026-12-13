import assert from 'node:assert/strict';
import { test } from 'node:test';

import { batches, parseReferences } from './references.ts';

const entry = {
  problem_id: 4,
  language: 'cpp',
  label: 'claude-opus-5-5 · plain #1',
  source: 'int main() {}',
};

test('a generator file is read with or without its wrapper', () => {
  for (const text of [
    JSON.stringify({ references: [entry] }),
    JSON.stringify([entry]),
  ]) {
    const parsed = parseReferences(text);
    assert.ok(parsed.ok);
    assert.deepEqual(parsed.references, [entry]);
  }
});

test('a missing label reads as empty, a bad entry names its place', () => {
  const { label: _, ...unlabelled } = entry;
  const parsed = parseReferences(JSON.stringify([unlabelled]));
  assert.ok(parsed.ok);
  assert.equal(parsed.references[0].label, '');

  const bad = parseReferences(
    JSON.stringify([entry, { ...entry, source: '  ' }]),
  );
  assert.deepEqual(bad, { ok: false, error: { kind: 'entry', index: 1 } });
  assert.deepEqual(parseReferences('{'), {
    ok: false,
    error: { kind: 'json' },
  });
  assert.deepEqual(parseReferences('{"problems": []}'), {
    ok: false,
    error: { kind: 'shape' },
  });
});

test('batches never exceed their size', () => {
  assert.deepEqual(batches([1, 2, 3, 4, 5], 2), [[1, 2], [3, 4], [5]]);
  assert.deepEqual(batches([], 2), []);
});
