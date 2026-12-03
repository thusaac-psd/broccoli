import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

import {
  DEFAULT_SCORING_MODE,
  getConfiguredScoringMode,
} from './config-rules.ts';

test('the default scoring mode is the one the manifest schema fills in', () => {
  const manifest = readFileSync(
    new URL('../../plugin.toml', import.meta.url),
    'utf8',
  );
  const section =
    manifest.split('[config.contest.properties.scoring_mode]')[1] ?? '';
  const declared = /^default = "([a-z_]+)"$/m.exec(section)?.[1];
  assert.equal(DEFAULT_SCORING_MODE, declared);
});

test('a form without a scoring mode reads as the schema default, the best of each subtask', () => {
  assert.equal(getConfiguredScoringMode(undefined), 'sum_best_subtask');
  assert.equal(getConfiguredScoringMode({}), 'sum_best_subtask');
  assert.equal(
    getConfiguredScoringMode({ scoring_mode: 'bogus' }),
    'sum_best_subtask',
  );
});

test('a form keeps the scoring mode it sets', () => {
  for (const mode of [
    'max_submission',
    'sum_best_subtask',
    'best_tokened_or_last',
  ] as const) {
    assert.equal(getConfiguredScoringMode({ scoring_mode: mode }), mode);
  }
});
