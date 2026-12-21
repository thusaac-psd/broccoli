import assert from 'node:assert/strict';
import { test } from 'node:test';

import { FRAME_RATE } from '@broccoli/web-sdk/motion';

import { obsFps, slowSources, underFull } from './frame-rate.ts';

const program = 'http://venue.lan/screen/contests/1/program#key=k';

test('a Broccoli page keeping its own rate under 60 is slow, one following OBS is not', () => {
  assert.deepEqual(
    slowSources([
      { inputName: 'own 30', url: program, fps_custom: true, fps: 30 },
      { inputName: 'own default', url: program, fps_custom: true },
      { inputName: 'own 60', url: program, fps_custom: true, fps: 60 },
      { inputName: 'follows OBS', url: program, fps: 30 },
      {
        inputName: 'not ours',
        url: 'https://example.com/chat',
        fps_custom: true,
        fps: 30,
      },
      { inputName: 'no address', url: '', fps_custom: true, fps: 30 },
    ]),
    [
      { inputName: 'own 30', fps: 30 },
      { inputName: 'own default', fps: 30 },
    ],
  );
});

test('59.94 counts as full, 30 and 50 do not', () => {
  assert.deepEqual(underFull(obsFps(60000, 1001), []), []);
  assert.deepEqual(underFull(FRAME_RATE, []), []);
  assert.deepEqual(underFull(null, []), []);
  assert.deepEqual(underFull(obsFps(30, 1), []), ['OBS 30 fps']);
  assert.deepEqual(
    underFull(50, [{ inputName: 'Broccoli overlay', fps: 30 }]),
    ['OBS 50 fps', 'Broccoli overlay 30 fps'],
  );
  assert.deepEqual(underFull(obsFps(30000, 1001), []), ['OBS 29.97 fps']);
});
