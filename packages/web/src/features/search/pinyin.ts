import { pinyin } from 'pinyin-pro';

import type { Readings } from './match';

const known = new Map<string, readonly string[]>();

/**
 * Every toneless reading of a character. A name's characters are looked up
 * one by one with all their readings, so 重庆 is found by `chongqing` and
 * `zhongqing` alike and a surname never depends on guessing its context.
 */
export const readingsOf: Readings = (char) => {
  let readings = known.get(char);
  if (!readings) {
    readings = [
      ...new Set(
        pinyin(char, { multiple: true, toneType: 'none', type: 'array' }),
      ),
    ].filter((reading) => /^[a-zü]+$/.test(reading));
    known.set(char, readings);
  }
  return readings;
};
