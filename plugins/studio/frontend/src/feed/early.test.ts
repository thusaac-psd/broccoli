import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  EARLY_FRESH_MS,
  EarlyFeeds,
  type EarlyHost,
  earlyUrls,
} from './early.ts';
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

test('a team shot plays the screen and the webcam early, a split one feed a team', () => {
  const at = (teams: number[], screens: boolean) =>
    earlyUrls('http://relay', 3, teams, screens).map((url) =>
      url.replace('http://relay/c3/', '').replace('/whep', ''),
    );
  assert.deepEqual(at([7], true), ['u7/screen', 'u7/cam']);
  assert.deepEqual(at([7, 8], true), ['u7/screen', 'u8/screen']);
  assert.deepEqual(at([], true), []);
  assert.deepEqual(earlyUrls(null, 3, [7], true), []);
});

test('no screen plays early while screens may not go on air', () => {
  for (const teams of [[7], [7, 8]]) {
    for (const url of earlyUrls('http://relay', 3, teams, false)) {
      assert.match(url, /\/cam\/whep$/);
    }
  }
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
