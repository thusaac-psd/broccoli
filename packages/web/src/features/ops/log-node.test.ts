import assert from 'node:assert/strict';
import { test } from 'node:test';

import { logNodeParam, parseLogNode } from './log-node.ts';

test('a node survives the page parameter, colons in its id included', () => {
  for (const node of [
    { role: 'server', id: 'srv-1' },
    { role: 'worker', id: 'lab:pc:07' },
  ] as const) {
    assert.deepEqual(parseLogNode(logNodeParam(node)), node);
  }
});

test('a parameter that names no node reads as none', () => {
  for (const param of [null, '', 'worker:', 'gateway:g1', 'lab-pc-07']) {
    assert.equal(parseLogNode(param), null);
  }
});
