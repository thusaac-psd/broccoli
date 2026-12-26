import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  editorSectionOf,
  editorSectionOfHash,
  problemEditorPath,
  sectionInView,
  sectionsNeedingWork,
} from './editor-sections.ts';

test('each readiness issue points at the section that fixes it', () => {
  assert.equal(editorSectionOf({ code: 'no_test_cases' }), 'tests');
  assert.equal(
    editorSectionOf({
      code: 'no_provider',
      provides: 'problem_type',
      key: 'batch',
    }),
    'statement',
  );
  assert.equal(
    editorSectionOf({
      code: 'no_provider',
      provides: 'checker_language',
      key: 'cpp',
    }),
    'settings',
  );
  assert.equal(
    editorSectionOf({
      code: 'no_checker_source',
      format: 'testlib',
      plugin_id: 'p',
      namespace: 'n',
    }),
    'settings',
  );
  assert.equal(
    editorSectionOf({ code: 'configs_unchecked', plugin_id: 'p' }),
    'settings',
  );
  assert.equal(editorSectionOf({ code: 'no_problems' }), null);
});

test('settings need work when a plugin finds a setting wrong', () => {
  const sections = sectionsNeedingWork({
    problem_id: 1,
    title: 'A',
    label: null,
    ready: false,
    issues: [{ code: 'no_test_cases' }],
    config_issues: [
      {
        plugin_id: 'p',
        scope: 'problem',
        ref_id: '1',
        contest_id: null,
        problem_id: 1,
        label: null,
        namespace: 'n',
        json_schema: null,
        errors: [],
      },
    ],
  });
  assert.deepEqual([...sections].sort(), ['settings', 'tests']);
  assert.equal(sectionsNeedingWork(undefined).size, 0);
});

test('an address hash names a section only when it is one', () => {
  assert.equal(editorSectionOfHash('#tests'), 'tests');
  assert.equal(editorSectionOfHash('tests'), 'tests');
  assert.equal(editorSectionOfHash('#nope'), null);
  assert.equal(editorSectionOfHash(''), null);
});

test('the section in view is the last one scrolled to the top, or the last at the end', () => {
  const tops = [
    { section: 'statement' as const, top: 0 },
    { section: 'attachments' as const, top: 800 },
    { section: 'tests' as const, top: 1200 },
  ];
  assert.equal(sectionInView(tops, 0, false, 80), 'statement');
  assert.equal(sectionInView(tops, 730, false, 80), 'attachments');
  assert.equal(sectionInView(tops, 1150, false, 80), 'tests');
  assert.equal(sectionInView(tops, 500, true, 80), 'tests');
  assert.equal(sectionInView([], 0, false, 80), null);
});

test("a problem's editor opens inside the contest it was reached from", () => {
  assert.equal(problemEditorPath(3), '/problems/3?tab=edit');
  assert.equal(
    problemEditorPath(3, { contestId: 7, section: 'settings' }),
    '/contests/7/problems/3?tab=edit#settings',
  );
});
