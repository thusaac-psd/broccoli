import assert from 'node:assert/strict';
import { test } from 'node:test';

import { buildSubtaskResults, NO_SCORE, scoreText } from './breakdown.ts';

const subtask = {
  name: 'Small',
  scoring_method: 'sum' as const,
  max_score: 40,
  depends_on: [],
};

test('a subtask whose score has not been read is unknown, never 0', () => {
  for (const subtaskScores of [null, undefined]) {
    const [result] = buildSubtaskResults({
      taskSubtasks: [subtask],
      subtaskScores,
    });
    assert.equal(result.score, null);
    assert.equal(scoreText(result.score), NO_SCORE);
  }
});

test('a judged subtask shows what it scored', () => {
  const [result] = buildSubtaskResults({
    taskSubtasks: [subtask],
    subtaskScores: [
      {
        name: 'Small',
        scoring_method: 'sum',
        max_score: 30,
        score: 12.5,
        gated: false,
      },
    ],
  });
  assert.equal(result.subtask.max_score, 30);
  assert.equal(scoreText(result.score), '12.50');
  assert.equal(scoreText(0), '0');
});
