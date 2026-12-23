import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  EARLY_FRESH_MS,
  EarlyFeeds,
  type EarlyHost,
  earlyUrls,
} from './early.ts';
import type { NextFeeds } from './types.ts';
import type { FeedState } from './whep.ts';

/** A page whose clock, frames and relay the test drives. */
function page() {
  let now = 0;
  const plays = new Map<
    string,
    {
      video: HTMLVideoElement;
      draw: () => void;
      state: (state: FeedState) => void;
      leave: () => void;
      stopped: boolean;
      removed: boolean;
    }
  >();
  const made: { frame: () => void; removed: boolean }[] = [];
  const host: EarlyHost = {
    video: () => {
      const video = {
        frame: () => {},
        removed: false,
        requestVideoFrameCallback(onFrame: () => void) {
          this.frame = onFrame;
        },
        remove() {
          this.removed = true;
        },
      };
      made.push(video);
      return video as unknown as HTMLVideoElement;
    },
    play: (url, video, onState, _token, _fast, onLeave) => {
      const fake = made[made.length - 1]!;
      const play = {
        video,
        draw: () => fake.frame(),
        state: onState,
        leave: () => onLeave?.(),
        stopped: false,
        get removed() {
          return fake.removed;
        },
      };
      plays.set(url, play);
      return () => {
        play.stopped = true;
      };
    },
    now: () => now,
  };
  return {
    feeds: new EarlyFeeds(host),
    at: (url: string) => plays.get(url)!,
    asked: () => [...plays.keys()],
    pass: (ms: number) => {
      now += ms;
    },
  };
}

const HEARS = { onState: () => {}, onLeave: () => {} };

/** What plays early of `next`, as `u7/cam`. */
const plays = (next: NextFeeds | null, screens: boolean) =>
  earlyUrls('http://relay', 3, next, screens).map((url) =>
    url.replace('http://relay/c3/', '').replace('/whep', ''),
  );

test('each shot plays early the feeds it plays on air, screens allowed or not', () => {
  const team = (view?: NextFeeds['view']): NextFeeds => ({
    scene: 'team',
    teams: [7],
    view,
  });
  const split = (view?: NextFeeds['view']): NextFeeds => ({
    scene: 'split',
    teams: [7, 8],
    view,
  });
  for (const [next, open, held] of [
    [team(), ['u7/screen', 'u7/cam'], ['u7/cam']],
    [team('cam'), ['u7/cam'], ['u7/cam']],
    // A team shot has no such view: it plays as if it asked for none.
    [team('both'), ['u7/screen', 'u7/cam'], ['u7/cam']],
    [split(), ['u7/screen', 'u8/screen'], ['u7/cam', 'u8/cam']],
    [split('cam'), ['u7/cam', 'u8/cam'], ['u7/cam', 'u8/cam']],
    [
      split('both'),
      ['u7/screen', 'u7/cam', 'u8/screen', 'u8/cam'],
      ['u7/cam', 'u8/cam'],
    ],
    // A split of one team is a split still.
    [{ scene: 'split', teams: [7] }, ['u7/screen'], ['u7/cam']],
    [null, [], []],
  ] satisfies [NextFeeds | null, string[], string[]][]) {
    assert.deepEqual(plays(next, true), open, JSON.stringify(next));
    assert.deepEqual(plays(next, false), held, JSON.stringify(next));
  }
  assert.deepEqual(earlyUrls(null, 3, team(), true), []);
});

test('the same teams seen another way open and close only the feeds that differ', () => {
  const { feeds, at, asked } = page();
  const teams = [7, 8];
  feeds.want(plays({ scene: 'split', teams, view: 'both' }, true));
  feeds.want(plays({ scene: 'split', teams, view: 'cam' }, true));
  assert.equal(asked().length, 4);
  assert.deepEqual(
    asked().filter((url) => at(url).stopped),
    ['u7/screen', 'u8/screen'],
  );
  feeds.want(plays({ scene: 'split', teams }, true));
  assert.equal(at('u7/cam').stopped && at('u8/cam').stopped, true);
  assert.equal(at('u7/screen').stopped || at('u8/screen').stopped, false);
});

test('only the feeds wanted now play: each other is closed at once', () => {
  const { feeds, at, asked } = page();
  feeds.want(['a', 'b']);
  feeds.want(['b', 'c']);
  assert.deepEqual(asked(), ['a', 'b', 'c']);
  assert.equal(at('a').stopped && at('a').removed, true);
  assert.equal(at('b').stopped, false);
  feeds.close();
  assert.equal(at('b').stopped && at('c').stopped, true);
});

test('a cut takes over a feed only while it plays and draws', () => {
  const { feeds, at, pass } = page();
  feeds.want(['a']);
  assert.equal(feeds.take('a', HEARS), null, 'still connecting');
  at('a').state('playing');
  assert.equal(feeds.take('a', HEARS), null, 'no frame yet');
  at('a').draw();
  assert.equal(feeds.ready('a'), true);
  pass(EARLY_FRESH_MS);
  assert.equal(feeds.take('a', HEARS), null, 'no frame for a second');
  at('a').draw();
  at('a').state('down');
  assert.equal(feeds.take('a', HEARS), null, 'dropped');
  assert.equal(feeds.take('b', HEARS), null, 'never asked for');
  // What no cut took is still the page's to close.
  feeds.want([]);
  assert.equal(at('a').stopped, true);
});

test('a feed taken over belongs to its slot: it hears of it, and the page never closes it', () => {
  const { feeds, at } = page();
  feeds.want(['a']);
  at('a').state('playing');
  at('a').draw();
  const heard: string[] = [];
  const taken = feeds.take('a', {
    onState: (state) => heard.push(state),
    onLeave: () => heard.push('leave'),
  });
  assert.equal(taken?.video, at('a').video);
  feeds.want([]);
  assert.equal(at('a').stopped || at('a').removed, false);
  at('a').leave();
  at('a').state('down');
  assert.deepEqual(heard, ['leave', 'down']);
  taken?.stop();
  assert.equal(at('a').stopped, true);
});
