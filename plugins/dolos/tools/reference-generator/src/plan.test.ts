import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  type Brief,
  extractCode,
  languageName,
  pickLanguages,
  plan,
  prompt,
  referenceLabel,
} from './plan.ts';

const brief: Brief = {
  contest_id: 7,
  problems: [
    {
      problem_id: 1,
      label: 'A',
      title: 'Sum',
      statement: 'Add two numbers.',
      time_limit: 1000,
      memory_limit: 262144,
    },
    {
      problem_id: 2,
      label: 'B',
      title: 'Path',
      statement: 'Find a path.',
      time_limit: 2000,
      memory_limit: 524288,
    },
  ],
  languages: ['cpp17', 'python3', 'java'],
};

test('languages are named the way a contestant would ask', () => {
  assert.equal(languageName('cpp17'), 'C++');
  assert.equal(languageName('gnu++20'), 'C++');
  assert.equal(languageName('c'), 'C');
  assert.equal(languageName('pypy3'), 'Python 3');
  assert.equal(languageName('java'), 'Java');
  assert.equal(languageName('javascript'), 'JavaScript');
  assert.equal(languageName('kotlin'), 'kotlin');
});

test('the plan cycles prompt styles and keeps only the problems asked for', () => {
  const jobs = plan(brief, ['cpp'], 4);
  assert.equal(jobs.length, 8);
  assert.deepEqual(
    jobs.filter((j) => j.problem.label === 'A').map((j) => j.style),
    ['direct', 'student', 'explained', 'direct'],
  );
  assert.deepEqual(
    plan(brief, ['cpp', 'python3'], 1, ['b']).map((j) => [
      j.problem.label,
      j.language,
    ]),
    [
      ['B', 'cpp'],
      ['B', 'python3'],
    ],
  );
  assert.equal(
    referenceLabel('deepseek-chat', jobs[1]),
    'deepseek-chat · student #2',
  );
});

test('a prompt carries the statement, the limits and the language', () => {
  const text = prompt(brief.problems[1], 'python3', 'explained');
  assert.match(text, /# Path/);
  assert.match(text, /Time limit: 2000 ms\. Memory limit: 512 MiB\./);
  assert.match(text, /Python 3 solution/);
});

test('the longest code block is the program', () => {
  const answer =
    'Idea: add.\n```text\n1 2\n```\nCode:\n```cpp\nint main() {\n  return 0;\n}\n```\n';
  assert.equal(extractCode(answer), 'int main() {\n  return 0;\n}\n');
  assert.equal(extractCode('  print(1)  '), 'print(1)');
});

test('languages default to the most submitted two', () => {
  assert.deepEqual(pickLanguages(brief), ['cpp17', 'python3']);
  assert.deepEqual(pickLanguages(brief, ['rust ']), ['rust']);
  assert.deepEqual(pickLanguages({ ...brief, languages: [] }), [
    'cpp',
    'python3',
  ]);
});
