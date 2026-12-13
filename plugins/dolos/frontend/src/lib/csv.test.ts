import assert from 'node:assert/strict';
import { test } from 'node:test';

import { csvHeader, csvLine, csvRow, type ExportRow } from './csv.ts';

test('CSV preserves free text and neutralizes spreadsheet formulas', () => {
  assert.equal(
    csvLine([
      '张,三',
      'said "yes"\nnext',
      null,
      '   =1',
      '+1',
      '-1',
      '@name',
      '\tcmd',
      '\rline',
      0,
      false,
    ]),
    '"张,三","said ""yes""\nnext",,\'   =1,\'+1,\'-1,\'@name,\'\tcmd,"\'\rline",0,false\r\n',
  );
});

const pair: ExportRow = {
  label: 'A',
  title: 'Sum',
  problem_id: 11,
  id: 5,
  run_id: 12,
  grammar: 'cpp',
  left_user: 1,
  right_user: 2,
  left_username: 'alice',
  right_username: 'bob',
  left_display_name: null,
  right_display_name: '王明',
  left_submission: 7,
  right_submission: 8,
  left_language: 'cpp',
  right_language: 'cpp',
  review: 'confirmed',
  versions_changed: true,
  reviewed_left: 6,
  reviewed_right: 8,
  similarity: 0.65,
  longest: 10,
  overlap: 20,
  note: 'checked',
  reviewer: 'judge',
  reviewed_at_utc: '2026-12-13T05:00:00.000Z',
};
const context = { contestId: 3, threshold: 65, origin: 'https://example.org' };

test('changed submissions keep the review and return to the queue at the exact threshold', () => {
  assert.equal(csvHeader('pairs').split(',').length, 29);
  assert.equal(
    csvRow(pair, context),
    'A,Sum,alice,bob,65.00,true,confirmed,true,,王明,7,8,cpp,cpp,true,6,8,10,20,judge,2026-12-13T05:00:00.000Z,checked,65.00,3,11,12,5,https://example.org/contests/3/submissions/7,https://example.org/contests/3/submissions/8\r\n',
  );
  assert.match(
    csvRow({ ...pair, versions_changed: false }, context),
    /true,confirmed,false/,
  );
  assert.match(
    csvRow({ ...pair, similarity: 0.64999 }, context),
    /65.00,false,confirmed,false/,
  );
});

test('AI matches use their own flag threshold, directional coverage and reference revision', () => {
  assert.equal(csvHeader('matches').split(',').length, 27);
  assert.equal(
    csvRow(
      {
        label: 'A',
        title: 'Sum',
        problem_id: 11,
        id: 3,
        run_id: 12,
        grammar: 'cpp',
        user_id: 1,
        username: 'alice',
        display_name: null,
        submission_id: 7,
        language: 'cpp',
        reference_id: 2,
        reference_label: '=model',
        reference_revision: 3,
        reference_language: 'cpp',
        similarity: 0.7,
        submission_share: 0.7,
        reference_share: 0.8125,
        longest: 10,
        overlap: 20,
        review: 'unreviewed',
        reviewer: null,
        reviewed_at_utc: null,
        note: '',
      },
      { ...context, threshold: 75 },
    ),
    "A,Sum,alice,,7,'=model,70.00,false,unreviewed,false,70.00,81.25,cpp,cpp,2,3,10,20,,,,75.00,3,11,12,3,https://example.org/contests/3/submissions/7\r\n",
  );
});
