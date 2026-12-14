import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mock, test } from 'node:test';

import { type ObsLink, ObsSocket, type Socket } from './obs-socket.ts';

const b64 = (text: string) =>
  createHash('sha256').update(text).digest('base64');

/** OBS's side of one connection, answering as obs-websocket 5 does. */
class FakeObs implements Socket {
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onclose: ((event: { code: number }) => void) | null = null;
  readonly sent: { op: number; d: Record<string, unknown> }[] = [];
  private readonly password: string | null;

  constructor(password: string | null) {
    this.password = password;
    queueMicrotask(() =>
      this.push(0, {
        rpcVersion: 1,
        ...(password
          ? { authentication: { salt: 'salt', challenge: 'challenge' } }
          : {}),
      }),
    );
  }

  push(op: number, d: Record<string, unknown>) {
    this.onmessage?.({ data: JSON.stringify({ op, d }) });
  }

  send(data: string) {
    const message = JSON.parse(data) as {
      op: number;
      d: Record<string, unknown>;
    };
    this.sent.push(message);
    if (message.op === 1) {
      const expected = this.password
        ? b64(b64(`${this.password}salt`) + 'challenge')
        : undefined;
      if (message.d.authentication !== expected) {
        this.onclose?.({ code: 4009 });
        return;
      }
      this.push(2, { negotiatedRpcVersion: 1 });
    } else if (message.op === 6) {
      const ok = message.d.requestType !== 'Nope';
      this.push(7, {
        requestType: message.d.requestType,
        requestId: message.d.requestId,
        requestStatus: ok
          ? { result: true, code: 100 }
          : { result: false, code: 204, comment: 'unknown request' },
        responseData: { echo: message.d.requestData },
      });
    }
  }

  close() {
    this.onclose?.({ code: 1000 });
  }
}

const settle = () => new Promise((resolve) => setImmediate(resolve));

test('signs in with the password and answers requests', async () => {
  const links: ObsLink[] = [];
  let obs: FakeObs | null = null;
  const socket = new ObsSocket({
    address: 'ws://obs',
    password: 'secret',
    open: () => (obs = new FakeObs('secret')),
    onLink: (link) => links.push(link),
    onEvent: () => {},
  });
  socket.start();
  await settle();
  assert.deepEqual(links, ['connecting', 'connected']);
  assert.equal(obs!.sent[0]?.d.eventSubscriptions, 1 | 4 | 64);
  assert.deepEqual(
    await socket.request('SetCurrentProgramScene', { sceneName: 'Studio' }),
    { echo: { sceneName: 'Studio' } },
  );
  await assert.rejects(socket.request('Nope'), /204 unknown request/);
  socket.stop();
});

test('a wrong password stops it trying; OBS going away retries with a growing wait', async () => {
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    const links: ObsLink[] = [];
    let opened = 0;
    const wrong = new ObsSocket({
      address: 'ws://obs',
      password: 'guess',
      open: () => {
        opened += 1;
        return new FakeObs('secret');
      },
      onLink: (link) => links.push(link),
      onEvent: () => {},
    });
    wrong.start();
    await settle();
    mock.timers.tick(60_000);
    await settle();
    assert.equal(opened, 1);
    assert.equal(links[links.length - 1], 'wrong-password');

    opened = 0;
    const away = new ObsSocket({
      address: 'ws://obs',
      password: '',
      open: () => {
        opened += 1;
        throw new Error('refused');
      },
      onLink: () => {},
      onEvent: () => {},
    });
    away.start();
    // Tries at 0, then after 1, 2, 4, 8 and 10 seconds.
    for (const wait of [1_000, 2_000, 4_000, 8_000, 10_000]) {
      mock.timers.tick(wait - 1);
      const before = opened;
      mock.timers.tick(1);
      assert.equal(opened, before + 1, `after ${wait} ms`);
    }
    away.stop();
  } finally {
    mock.timers.reset();
  }
});
