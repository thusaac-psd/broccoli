import assert from 'node:assert/strict';
import { test } from 'node:test';

import { FRAME_RATE } from '../scenes/flight.ts';
import { frameRateSummary, obsFps, slowSources } from './frame-rate.ts';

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
  assert.equal(frameRateSummary(obsFps(60000, 1001), []), null);
  assert.equal(frameRateSummary(FRAME_RATE, []), null);
  assert.equal(frameRateSummary(null, []), null);
  assert.equal(
    frameRateSummary(obsFps(30, 1), []),
    'Drawn under 60 fps: OBS 30 fps',
  );
  assert.equal(
    frameRateSummary(50, [{ inputName: 'Broccoli overlay', fps: 30 }]),
    'Drawn under 60 fps: OBS 50 fps and Broccoli overlay 30 fps',
  );
  assert.equal(
    frameRateSummary(obsFps(30000, 1001), []),
    'Drawn under 60 fps: OBS 29.97 fps',
  );
});
