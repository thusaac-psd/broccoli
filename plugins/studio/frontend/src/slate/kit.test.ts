import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

import {
  contrast,
  EMPTY_KIT,
  kitPictures,
  kitSlot,
  needsPlate,
  plateOf,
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
  assert.ok(contrast('#ffffff', TONE.dark.ground) >= 4.5);
  assert.ok(contrast('#000000', TONE.light.ground) >= 4.5);
});

test('a kit colour text cannot read on is not used', () => {
  const dark = readKit({ accent: '#f2cf5b', secondary: '#1a1f2b' });
  assert.equal(readableColour(dark, 'accent'), '#f2cf5b');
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

test('a logo filling its picture sits on a card, whatever its shade', () => {
  const white = { asset: hash('a'), luma: 0.9, opaque: true };
  assert.equal(plateOf(white, 'dark'), 'card');
  assert.equal(plateOf({ ...white, luma: 0.1 }, 'light'), 'card');
  assert.equal(plateOf({ asset: hash('a'), luma: 0.1 }, 'dark'), 'dark');
  assert.equal(plateOf({ asset: hash('a'), luma: 0.9 }, 'dark'), undefined);
  const kit = readKit({
    logo: hash('a'),
    logo_opaque: true,
    sponsors: [{ asset: hash('b'), luma: 0.9, opaque: true }],
  });
  assert.equal(kit.logo_opaque, true);
  assert.equal(kit.sponsors[0]!.opaque, true);
  assert.equal(readKit({ logo_opaque: 'yes' }).logo_opaque, undefined);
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

test('every text colour of the theme reads on its ground, in either tone', () => {
  const css = readFileSync(new URL('../screen.css', import.meta.url), 'utf8');
  const block = (selector: string): string => {
    const at = css.indexOf(`${selector} {`);
    assert.ok(at >= 0, selector);
    return css.slice(at, css.indexOf('}', at));
  };
  const colours = (rule: string): string[] =>
    [
      ...rule.matchAll(
        /--bc-(?:paper|paper-2|slate-accent|slate-secondary): (#[0-9a-f]{6});/g,
      ),
    ].map((m) => m[1]);
  for (const [tone, selector] of [
    ['dark', '.bc-screen .bc-slate'],
    ['light', ".bc-screen .bc-slate[data-tone='light']"],
  ] as const) {
    const found = colours(block(selector));
    assert.equal(found.length, 4, tone);
    for (const colour of found) {
      assert.ok(
        contrast(colour, TONE[tone].ground) >= 4.5,
        `${tone} ${colour}: ${contrast(colour, TONE[tone].ground).toFixed(2)}`,
      );
    }
  }
});
