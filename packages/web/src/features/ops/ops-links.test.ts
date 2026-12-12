import assert from 'node:assert/strict';
import { test } from 'node:test';

import { parseLogNode } from './log-node.ts';
import { logsHref, queueHref } from './ops-links.ts';

const params = (href: string) => new URL(href, 'http://x').searchParams;

test('a queue link carries only the filters it names', () => {
  assert.equal(queueHref({}), '/admin/system?tab=queue');
  const p = params(queueHref({ q: '#42', phase: 'running', problem: 7 }));
  assert.equal(p.get('q'), '#42');
  assert.equal(p.get('phase'), 'running');
  assert.equal(p.get('problem'), '7');
  assert.equal(params(queueHref({ phase: 'waiting' })).get('phase'), null);
});

test('a logs link opens the node it names, whatever its id holds', () => {
  const node = { role: 'worker', id: 'lab pc:07&x' } as const;
  const p = params(logsHref(node));
  assert.equal(p.get('tab'), 'logs');
  assert.deepEqual(parseLogNode(p.get('node')), node);
});
