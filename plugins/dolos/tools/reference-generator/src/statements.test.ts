import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { BriefProblem } from './plan.ts';
import {
  needsStatement,
  parseStatements,
  resolveStatements,
  splitByTitles,
} from './statements.ts';

const problem = (
  problem_id: number,
  label: string,
  title: string,
  statement: string,
): BriefProblem => ({
  problem_id,
  label,
  title,
  statement,
  time_limit: 1000,
  memory_limit: 262144,
});

const body = (what: string) => [
  `${what}的题目描述，输入输出格式与样例都在这里写清楚了。`,
  '输入第一行一个整数 n。',
  '输出一个整数。',
];

test('a note that points to the PDF is not a statement', () => {
  assert.equal(needsStatement('请下载比赛 PDF 查看题面。'), true);
  assert.equal(
    needsStatement('See day1_encrypted.pdf for the statement.'),
    true,
  );
  assert.equal(needsStatement(''), true);
  assert.equal(needsStatement(body('最大子段和').join('\n')), false);
});

test('each problem gets its part of the PDF, past a contents table', () => {
  const lines = [
    '2026 春季选拔赛',
    'A 最大子段和 maxsum',
    'B 最短路 path',
    'C 树上询问 tree',
    'A. 最大子段和',
    ...body('最大子段和'),
    'B. 最短路',
    ...body('最短路'),
    '最大子段和 is mentioned in B, not a heading of its own here',
    'C. 树上询问',
    ...body('树上询问'),
  ];
  const parts = splitByTitles(lines, [
    { label: 'A', title: '最大子段和' },
    { label: 'B', title: '最短路' },
    { label: 'C', title: '树上询问' },
    { label: 'D', title: 'Not in the PDF' },
  ]);
  assert.deepEqual([...parts.keys()], ['A', 'B', 'C']);
  assert.equal(
    parts.get('A'),
    ['A. 最大子段和', ...body('最大子段和')].join('\n'),
  );
  assert.ok(parts.get('B')?.startsWith('B. 最短路'));
  assert.ok(parts.get('B')?.includes('mentioned in B'));
  assert.equal(parts.get('C'), ['C. 树上询问', ...body('树上询问')].join('\n'));
});

test('titles match across spacing, case and full-width forms', () => {
  const parts = splitByTitles(
    ['Ｐｒｏｂｌｅｍ Ａ： Tree  Queries', ...body('tree')],
    [{ label: 'A', title: 'tree queries' }],
  );
  assert.ok(parts.get('A')?.includes('输入第一行'));
});

test('a statements file wins, then the platform, then the PDF part, then the whole PDF', () => {
  const problems = [
    problem(1, 'A', 'One', '请下载 PDF。'),
    problem(2, 'B', 'Two', body('Two').join('\n')),
    problem(3, 'C', 'Three', '见附件'),
    problem(4, 'D', 'Four', '见附件'),
    problem(5, 'E', 'Five', '见附件'),
  ];
  const given = parseStatements(JSON.stringify({ a: 'from the file', 5: '' }));
  const parts = new Map([
    ['C', body('Three').join('\n')],
    ['D', 'D. Four'],
  ]);
  const { ready, missing } = resolveStatements(problems, given, parts, 'WHOLE');
  assert.deepEqual(
    ready.map((r) => [r.problem.label, r.source]),
    [
      ['A', 'statements file'],
      ['B', 'platform'],
      ['C', 'pdf'],
      ['D', 'whole pdf'],
      ['E', 'whole pdf'],
    ],
  );
  assert.equal(ready[0].problem.statement, 'from the file');
  assert.match(
    ready[3].problem.statement,
    /Solve only problem D, "Four"[\s\S]*WHOLE/,
  );
  assert.deepEqual(missing, []);

  const none = resolveStatements(problems, new Map(), new Map(), undefined);
  assert.deepEqual(
    none.missing.map((p) => p.label),
    ['A', 'C', 'D', 'E'],
  );
});

test('a statements file must map labels to text', () => {
  assert.throws(() => parseStatements('["A"]'), /JSON object/);
  assert.throws(() => parseStatements('{"A": 3}'), /statement of A/);
});
