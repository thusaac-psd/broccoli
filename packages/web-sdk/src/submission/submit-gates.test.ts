import assert from 'node:assert/strict';
import { describe, it } from 'node:test';

import { summarizeGates } from './submit-gates.ts';

describe('summarizeGates', () => {
  it('opens Submit and Run with no gate blocked', () => {
    assert.deepEqual(
      summarizeGates([{ id: 'quota', blocked: false, reason: 'Wait' }]),
      { isBlocked: false, blockReason: undefined, isRunBlocked: false },
    );
  });

  it('holds Run back only for a blocked gate that says so', () => {
    assert.deepEqual(
      summarizeGates([{ id: 'quota', blocked: true, reason: 'Wait' }]),
      { isBlocked: true, blockReason: 'Wait', isRunBlocked: false },
    );
    assert.deepEqual(
      summarizeGates([
        { id: 'late', blocked: false, reason: 'Not yet', blocksRun: true },
        { id: 'quota', blocked: true },
      ]),
      { isBlocked: true, blockReason: undefined, isRunBlocked: false },
    );
    assert.deepEqual(
      summarizeGates([
        { id: 'in-flight', blocked: true },
        { id: 'late', blocked: true, reason: 'Not yet', blocksRun: true },
      ]),
      { isBlocked: true, blockReason: 'Not yet', isRunBlocked: true },
    );
  });
});
