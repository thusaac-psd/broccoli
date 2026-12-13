import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  batches,
  generatorCommands,
  languageForFile,
  parseReferences,
} from './references.ts';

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

test('a code file is read in the language its extension names', () => {
  const languages = [
    { id: 'cpp', name: 'C++', extensions: ['cpp', 'cc', 'hpp'] },
    { id: 'java', name: 'Java', extensions: ['java'] },
    { id: 'python3', name: 'Python', extensions: ['py'] },
  ];
  const infer = (file: string) => languageForFile(file, languages);
  assert.equal(infer('sol.HPP'), 'cpp');
  assert.equal(infer('sol.CPP'), 'cpp');
  assert.equal(infer('a.b.cc'), 'cpp');
  assert.equal(infer('main.py'), 'python3');
  assert.equal(infer('Main.java'), 'java');
  assert.equal(infer('notes.txt'), undefined);
  assert.equal(infer('Makefile'), undefined);
});

test('the generator commands name the contest files, in both shells', () => {
  for (const shell of ['posix', 'powershell'] as const) {
    const commands = generatorCommands(5, shell);
    assert.match(commands, /contest-5-problems\.json/);
    assert.match(commands, /--out .*contest-5-references\.json/);
    assert.match(commands, /pnpm install/);
  }
  assert.match(generatorCommands(5, 'powershell'), /\$env:DEEPSEEK_API_KEY/);
});
