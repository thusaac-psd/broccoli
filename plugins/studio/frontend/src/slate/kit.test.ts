import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  contrast,
  EMPTY_KIT,
  kitPictures,
  kitSlot,
  needsPlate,
  readableColour,
  readKit,
  SPONSORS_MAX,
  TONE,
} from './kit.ts';

const hash = (c: string) => c.repeat(64);

test('contrast matches the WCAG figures', () => {
  assert.equal(Math.round(contrast('#000000', '#ffffff') * 10) / 10, 21);
  assert.equal(contrast('#777777', '#777777'), 1);
  // The placeholder theme's slate colours pass on its dark frame.
  assert.ok(contrast('#d4a72c', TONE.dark.ground) >= 4.5);
  assert.ok(contrast('#8fb3e0', TONE.dark.ground) >= 4.5);
});

test('a kit colour text cannot read on is not used', () => {
  const dark = readKit({ accent: '#d4a72c', secondary: '#1a1f2b' });
  assert.equal(readableColour(dark, 'accent'), '#d4a72c');
  assert.equal(readableColour(dark, 'secondary'), null);
  // The same gold on a light frame is too faint.
  const light = readKit({ accent: '#d4a72c', tone: 'light' });
  assert.equal(readableColour(light, 'accent'), null);
  assert.equal(readableColour(EMPTY_KIT, 'accent'), null);
});

test('a sponsor logo gets a plate only where it would vanish', () => {
  assert.equal(needsPlate({ asset: hash('a'), luma: 0.1 }, 'dark'), true);
  assert.equal(needsPlate({ asset: hash('a'), luma: 0.9 }, 'dark'), false);
  assert.equal(needsPlate({ asset: hash('a'), luma: 0.9 }, 'light'), true);
  assert.equal(needsPlate({ asset: hash('a'), luma: 0.1 }, 'light'), false);
});

test('reading a kit keeps what draws and drops the rest', () => {
  const kit = readKit({
    logo: hash('a'),
    wordmark: 'wordmark.png',
    accent: 'gold',
    sponsors: [
      { asset: hash('b'), luma: 2 },
      { asset: 'nope', luma: 0.5 },
      ...Array.from({ length: 30 }, (_, i) => ({
        asset: i.toString(16).padStart(64, '0'),
        luma: 0.5,
      })),
    ],
  });
  assert.equal(kit.logo, hash('a'));
  assert.equal(kit.wordmark, undefined);
  assert.equal(kit.accent, undefined);
  assert.equal(kit.tone, 'dark');
  assert.equal(kit.sponsors.length, SPONSORS_MAX);
  assert.deepEqual(kit.sponsors[0], { asset: hash('b'), luma: 1 });
  assert.deepEqual(readKit(null), EMPTY_KIT);
});

test('kit pictures and slots', () => {
  const kit = readKit({
    logo: hash('a'),
    background: hash('a'),
    sponsors: [{ asset: hash('c'), luma: 0.5 }],
  });
  assert.deepEqual(kitPictures(kit), [hash('a'), hash('c')]);
  assert.equal(kitSlot('kit:logo'), 'logo');
  assert.equal(kitSlot('kit:sponsors'), null);
  assert.equal(kitSlot(hash('a')), null);
});
