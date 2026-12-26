import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { ExportedPair } from '../contract.gen.ts';
import { csvHeader, csvRow, habitsCsvHeader, habitsCsvRow } from './csv.ts';

test('each export names its columns in one header line', () => {
  assert.equal(
    csvHeader('pairs'),
    '\uFEFFproblem_label,problem_title,username_a,username_b,similarity_pct,flagged,review_status,needs_review,display_name_a,display_name_b,submission_id_a,submission_id_b,language_a,language_b,versions_changed,reviewed_submission_id_a,reviewed_submission_id_b,longest_match_fingerprints,overlap_fingerprints,reviewer,reviewed_at_utc,review_note,flag_threshold_pct,contest_id,problem_id,run_id,result_id,submission_url_a,submission_url_b\r\n',
  );
  assert.equal(
    csvHeader('matches'),
    '\uFEFFproblem_label,problem_title,username,display_name,submission_id,reference_label,similarity_pct,flagged,review_status,needs_review,submission_coverage_pct,reference_coverage_pct,language,reference_language,reference_id,reference_revision,matched_versions,versions_changed,reviewed_submission_id,reviewed_reference_id,reviewed_reference_revision,pass_id,longest_match_fingerprints,overlap_fingerprints,reviewer,reviewed_at_utc,review_note,flag_threshold_pct,contest_id,problem_id,run_id,result_id,submission_url\r\n',
  );
});

const pair: ExportedPair = {
  flag_at: null,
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
  left_disqualified: false,
  right_disqualified: false,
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

test('a pair is flagged by its own problem threshold when it has one', () => {
  const row = csvRow({ ...pair, similarity: 0.5, flag_at: 0.42 }, context);
  assert.match(row, /50.00,true,confirmed,true/);
  assert.match(row, /checked,42.00,3,/);
  assert.match(
    csvRow({ ...pair, similarity: 0.5, flag_at: null }, context),
    /50.00,false,confirmed,false/,
  );
});

test('AI matches use their own flag threshold, directional coverage and reference revision', () => {
  assert.equal(csvHeader('matches').split(',').length, 33);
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
        disqualified: false,
        submission_id: 7,
        language: 'cpp',
        reference_id: 2,
        reference_label: '=model',
        reference_revision: 3,
        versions: 4,
        best: true,
        versions_changed: true,
        reviewed_submission_id: 6,
        reviewed_reference_id: 1,
        reviewed_revision: 2,
        pass_id: 44,
        reference_language: 'cpp',
        similarity: 0.7,
        submission_share: 0.7,
        reference_share: 0.8125,
        longest: 10,
        overlap: 20,
        review: 'dismissed',
        reviewer: null,
        reviewed_at_utc: null,
        note: '',
      },
      { ...context, threshold: 70 },
    ),
    "A,Sum,alice,,7,'=model,70.00,true,dismissed,true,70.00,81.25,cpp,cpp,2,3,4,true,6,1,2,44,10,20,,,,70.00,3,11,12,3,https://example.org/contests/3/submissions/7\r\n",
  );
});

test('an AI signals row lists every reason it is flagged for', () => {
  assert.equal(
    habitsCsvRow(
      {
        problem_id: 11,
        label: 'B',
        title: 'Paths',
        user_id: 8,
        username: 'grace',
        display_name: null,
        disqualified: false,
        submission_id: 23,
        score: 9.2,
        note: null,
        stripped_from: null,
        marker: 'zephyrTally',
        structure: {
          submission_id: 21,
          score: 7.4,
          reference_id: 3,
          reference_label: 'model #2',
          alike: 0.625,
        },
        versions: 2,
        problems: 3,
        match_id: null,
        reference_similarity: null,
        review: 'confirmed',
        review_note: 'spoke to the team',
        review_changed: false,
        reasons: [
          { habit: 'reserve', shown: true },
          { habit: 'static_cast', shown: true },
          { habit: 'global_array', shown: false },
        ],
      },
      { ...context, threshold: 0 },
    ),
    'B,Paths,grace,,23,confirmed,false,spoke to the team,3,2,zephyrTally,,,9.20,reserve static_cast,global_array,7.40,model #2,62.50,21,,3,11,8,https://example.org/contests/3/submissions/23\r\n',
  );
  assert.equal(habitsCsvHeader.split(',').length, 25);
});
