import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Venue, VenueItem, VenueScreen } from '../contract.gen.ts';
import { screensShowing } from './usage.ts';

const slate = (id: number): VenueItem => ({
  kind: 'shot',
  shot: { scene: 'slate', params: { slate: id } },
});

const screen = (
  id: number,
  name: string | null,
  group: string | null,
  item: VenueItem | null,
): VenueScreen => ({
  id,
  name,
  group,
  item,
  code: null,
  paired_at_ms: null,
  seen_at_ms: 0,
  report: null,
  agent: null,
  key_id: null,
  key_waiting: false,
});

test('counts the paired screens a slate is on, by their own choice or their group’s', () => {
  const venue: Venue = {
    version: 1,
    plan: {
      groups: [
        { id: 'hall', name: '', item: slate(4) },
        { id: 'lobby', name: '', item: { kind: 'program' } },
      ],
    },
    screens: [
      screen(1, 'Left', 'hall', null),
      screen(2, 'Right', 'hall', slate(5)),
      screen(3, 'Lobby TV', 'lobby', slate(4)),
      screen(4, 'Moved', 'removed', null),
      screen(5, null, null, null),
    ],
  };
  assert.equal(screensShowing(venue, 4), 2);
  assert.equal(screensShowing(venue, 5), 1);
  assert.equal(screensShowing(venue, 6), 0);
});
