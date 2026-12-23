import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  feedUrl,
  playWhep,
  RETRY_LAST_MS,
  retryDelay,
  smallCopyOf,
} from './whep.ts';

test('a feed is asked for again sooner at first, then every ten seconds', () => {
  assert.deepEqual([0, 1, 2, 3, 4, 50].map(retryDelay), [
    1_000,
    2_000,
    5_000,
    RETRY_LAST_MS,
    RETRY_LAST_MS,
    RETRY_LAST_MS,
  ]);
});

test("a team's feed lives at its contest, user id and kind on the relay", () => {
  assert.equal(
    feedUrl('http://10.0.0.5:8889', 7, 42, 'screen'),
    'http://10.0.0.5:8889/c7/u42/screen/whep',
  );
});

test('a full feed’s small copy is the same path with -thumb', () => {
  const full = feedUrl('https://relay.test', 3, 41, 'screen');
  assert.equal(
    smallCopyOf(full),
    'https://relay.test/c3/u41/screen-thumb/whep',
  );
  assert.equal(
    smallCopyOf(feedUrl('https://relay.test', 3, 41, 'cam')),
    'https://relay.test/c3/u41/cam-thumb/whep',
  );
  const thumb = feedUrl('https://relay.test', 3, 41, 'cam-thumb');
  assert.equal(smallCopyOf(thumb), thumb);
});

/** A peer whose addresses, connection and end of gathering the test says. */
class FakePeer {
  static made: FakePeer[] = [];
  iceGatheringState = 'gathering';
  connectionState = 'new';
  localDescription = { sdp: 'offer' };
  onicecandidate: ((event: { candidate: object | null }) => void) | null = null;
  onicegatheringstatechange: (() => void) | null = null;
  onconnectionstatechange: (() => void) | null = null;
  constructor() {
    FakePeer.made.push(this);
  }
  addTransceiver() {}
  createOffer() {
    return Promise.resolve({});
  }
  setLocalDescription() {
    return Promise.resolve();
  }
  setRemoteDescription() {
    return Promise.resolve();
  }
  close() {}
  fail() {
    this.connectionState = 'failed';
    this.onconnectionstatechange?.();
  }
}

/** Lets every promise already settled run on. */
const flush = async () => {
  for (let i = 0; i < 20; i++) await Promise.resolve();
};

test('an offer leaves soon after its first address; once an answered try never played, the next waits for them all', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const page = globalThis as unknown as Record<string, unknown>;
  const before = {
    RTCPeerConnection: page['RTCPeerConnection'],
    document: page['document'],
    fetch: page['fetch'],
  };
  t.after(() => Object.assign(page, before));
  FakePeer.made = [];
  let answers = false;
  let offers = 0;
  Object.assign(page, {
    RTCPeerConnection: FakePeer,
    document: {
      hidden: false,
      addEventListener() {},
      removeEventListener() {},
    },
    fetch: (_url: string, init: RequestInit) => {
      if (init.method === 'POST') offers += 1;
      return Promise.resolve(
        new Response('answer', { status: answers ? 201 : 404 }),
      );
    },
  });
  const video = { requestVideoFrameCallback() {} };
  const stop = playWhep(
    'http://relay/c1/u2/cam/whep',
    video as unknown as HTMLVideoElement,
    () => {},
  );
  const pass = async (ms: number) => {
    t.mock.timers.tick(ms);
    await flush();
  };
  const address = () =>
    FakePeer.made[FakePeer.made.length - 1]!.onicecandidate?.({
      candidate: {},
    });
  await flush();
  address();
  await pass(49);
  assert.equal(offers, 0);
  await pass(1);
  assert.equal(offers, 1);

  // Refused, as a cold feed is: the next offer is as quick.
  await pass(1_000);
  address();
  answers = true;
  await pass(50);
  assert.equal(offers, 2);

  // Answered, and the connection failed: the next offer waits it out.
  FakePeer.made[1]!.fail();
  await pass(2_000);
  address();
  await pass(999);
  assert.equal(offers, 2);
  await pass(1);
  assert.equal(offers, 3);

  // And so does each after it, unless the browser says it has them all.
  FakePeer.made[2]!.fail();
  await pass(5_000);
  address();
  await pass(50);
  assert.equal(offers, 3);
  FakePeer.made[3]!.onicecandidate?.({ candidate: null });
  await flush();
  assert.equal(offers, 4);
  stop();
});
