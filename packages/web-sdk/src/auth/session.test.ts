import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { RefreshOutcome } from '../api/refresh-session.ts';
import {
  createSession,
  EXPIRED_HINT,
  followHint,
  INITIAL_SESSION,
  nextRefreshInMs,
  sentAs,
  sessionEffects,
  type SessionState,
  SessionUnreachableError,
  SIGNED_OUT_HINT,
  transition,
} from './session.ts';

function login(token: string, id = 7, expires_in = 300) {
  return {
    token,
    expires_in,
    id,
    username: `oj_${id}`,
    display_name: '选手',
    roles: ['contestant'],
    permissions: ['submission:submit'],
  };
}

const refreshed = (token: string): RefreshOutcome => ({
  status: 'refreshed',
  session: login(token),
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((r) => (resolve = r));
  return { promise, resolve };
}

function sessionWith(refresh: () => Promise<RefreshOutcome>) {
  const order: string[] = [];
  const session = createSession({
    refresh,
    withSettledCookie: async (run) => {
      order.push('revoke');
      return run();
    },
  });
  return { session, order };
}

test('a refresh that settles after sign-out does not sign the user back in', async () => {
  const pending = deferred<RefreshOutcome>();
  const { session } = sessionWith(() => pending.promise);
  session.dispatch({ type: 'signed-in', session: login('jwt-1') });

  const refreshing = session.refresh();
  await session.signOut(async () => undefined);
  pending.resolve(refreshed('jwt-2'));

  assert.equal(await refreshing, null);
  assert.equal(session.getState().status, 'signedOut');
});

test('a refresh that started before a login cannot replace its session', async () => {
  const pending = deferred<RefreshOutcome>();
  const { session } = sessionWith(() => pending.promise);
  const bootstrap = session.refresh();
  session.dispatch({ type: 'signed-in', session: login('jwt-login', 8) });
  pending.resolve(refreshed('jwt-stale'));

  assert.equal(await bootstrap, null);
  const state = session.getState();
  assert.equal(state.status === 'active' && state.token, 'jwt-login');
});

test('a refresh never signs anyone in from signed-out', async () => {
  let calls = 0;
  const { session } = sessionWith(async () => {
    calls += 1;
    return refreshed('jwt-2');
  });
  session.dispatch({ type: 'no-session' });

  assert.equal(await session.refresh(), null);
  assert.equal(calls, 0);
  assert.equal(session.getState().status, 'signedOut');
});

test('a refresh renews the token in place and returns it', async () => {
  const { session } = sessionWith(async () => refreshed('jwt-2'));
  session.dispatch({ type: 'signed-in', session: login('jwt-1') });

  assert.equal(await session.refresh(), 'jwt-2');
  const state = session.getState();
  assert.equal(state.status === 'active' && state.token, 'jwt-2');
});

test('an unreachable server keeps the session and its old token is not handed out as new', async () => {
  const { session } = sessionWith(async () => ({
    status: 'unavailable',
    retryInMs: 3_000,
  }));
  session.dispatch({ type: 'signed-in', session: login('jwt-1') });

  assert.equal(await session.refresh(), null);
  const state = session.getState();
  assert.equal(state.status, 'active');
  assert.equal(nextRefreshInMs(state), 3_000);
});

test('a rejected refresh signs out, as an expired session', async () => {
  const { session } = sessionWith(async () => ({ status: 'rejected' }));
  session.dispatch({ type: 'signed-in', session: login('jwt-1') });

  assert.equal(await session.refresh(), null);
  assert.deepEqual(session.getState(), {
    status: 'signedOut',
    epoch: 2,
    expired: true,
  });
});

test('signing out, or nobody signing in, is not an expired session', () => {
  const active = transition(INITIAL_SESSION, {
    type: 'signed-in',
    session: login('jwt-1'),
  });
  const out = transition(active, { type: 'signed-out' });
  assert.equal(out.status === 'signedOut' && out.expired, false);
  const none = transition(INITIAL_SESSION, { type: 'no-session' });
  assert.equal(none.status === 'signedOut' && none.expired, false);
});

test('signing in again clears an expired session', () => {
  const expired = transition(
    transition(INITIAL_SESSION, { type: 'signed-in', session: login('a') }),
    {
      type: 'refresh-settled',
      epoch: 1,
      outcome: { status: 'rejected' },
    },
  );
  assert.equal(expired.status === 'signedOut' && expired.expired, true);
  assert.equal(
    transition(expired, { type: 'signed-in', session: login('b') }).status,
    'active',
  );
});

test('logging in settles the bootstrap', () => {
  const next = transition(INITIAL_SESSION, {
    type: 'signed-in',
    session: login('jwt-1'),
  });
  assert.equal(next.status, 'active');
  assert.equal(nextRefreshInMs(next), 270_000);
});

test('a session signed in on a server that names no lifetime renews after 4.5 minutes', () => {
  // A server of the previous release, met during a rolling upgrade.
  const { expires_in: _, ...unnamed } = login('jwt-1');
  for (const session of [unnamed, { ...unnamed, expires_in: 0 }]) {
    const signedIn = transition(INITIAL_SESSION, {
      type: 'signed-in',
      session: session as ReturnType<typeof login>,
    });
    assert.equal(nextRefreshInMs(signedIn), 270_000);
  }
});

test('a session renews its token at nine tenths of the lifetime the server gave it', () => {
  // The server spreads its sessions' token lifetimes, so sessions that signed
  // in together renew apart.
  for (const [expiresIn, renewIn] of [
    [240, 216_000],
    [360, 324_000],
  ]) {
    const signedIn = transition(INITIAL_SESSION, {
      type: 'signed-in',
      session: login('jwt-1', 7, expiresIn),
    });
    assert.equal(nextRefreshInMs(signedIn), renewIn);
    const renewed = transition(signedIn, {
      type: 'refresh-settled',
      epoch: signedIn.epoch,
      outcome: { status: 'refreshed', session: login('jwt-2', 7, expiresIn) },
    });
    assert.equal(nextRefreshInMs(renewed), renewIn);
  }
});

test('an unreachable server settles the bootstrap as unreachable, retrying', () => {
  const next = transition(INITIAL_SESSION, {
    type: 'refresh-settled',
    epoch: INITIAL_SESSION.epoch,
    outcome: { status: 'unavailable', retryInMs: 2_000 },
  });
  assert.equal(next.status, 'unreachable');
  assert.equal(nextRefreshInMs(next), 2_000);
});

test('a session restored once the server answers again refetches what failed meanwhile', () => {
  const unreachable = transition(INITIAL_SESSION, {
    type: 'refresh-settled',
    epoch: INITIAL_SESSION.epoch,
    outcome: { status: 'unavailable', retryInMs: 2_000 },
  });
  const active = transition(unreachable, {
    type: 'refresh-settled',
    epoch: unreachable.epoch,
    outcome: refreshed('jwt-1'),
  });
  assert.equal(active.status, 'active');
  assert.deepEqual(sessionEffects(unreachable, active), {
    hint: '7',
    queries: 'refetch',
    toasts: null,
  });
});

test('sign-out revokes the cookie only after signing out locally', async () => {
  const { session, order } = sessionWith(async () => refreshed('jwt-2'));
  session.subscribe((next) => order.push(next.status));
  session.dispatch({ type: 'signed-in', session: login('jwt-1') });
  await session.signOut(async () => undefined);

  assert.deepEqual(order, ['active', 'signedOut', 'revoke']);
});

test('a sign-in or sign-out clears cached data and sets the hint for every tab', () => {
  const active = transition(INITIAL_SESSION, {
    type: 'signed-in',
    session: login('jwt-1'),
  });
  assert.deepEqual(sessionEffects(INITIAL_SESSION, active), {
    hint: '7',
    queries: 'clear',
    toasts: 'dismiss',
  });
  const out = transition(active, { type: 'signed-out' });
  assert.deepEqual(sessionEffects(active, out), {
    hint: SIGNED_OUT_HINT,
    queries: 'clear',
    toasts: 'dismiss',
  });
});

test('a restored session writes its hint and keeps what was fetched', () => {
  const active = transition(INITIAL_SESSION, {
    type: 'refresh-settled',
    epoch: INITIAL_SESSION.epoch,
    outcome: refreshed('jwt-1'),
  });
  assert.deepEqual(sessionEffects(INITIAL_SESSION, active), {
    hint: '7',
    queries: null,
    toasts: null,
  });
});

test('requests wait for the bootstrap, then carry the restored token', async () => {
  const pending = deferred<RefreshOutcome>();
  const { session } = sessionWith(() => pending.promise);
  void session.refresh();
  let sent: string | null | undefined;
  const request = session.sendAs().then((as) => {
    sent = as.token;
  });
  await Promise.resolve();
  assert.equal(sent, undefined, 'nothing is sent while bootstrapping');
  pending.resolve(refreshed('jwt-1'));
  await request;
  assert.equal(sent, 'jwt-1');
});

test('requests go out at once when nobody is signed in', async () => {
  const { session } = sessionWith(async () => refreshed('unused'));
  session.dispatch({ type: 'no-session' });
  assert.equal((await session.sendAs()).token, null);
});

test('requests go out at once when no bootstrap was started', async () => {
  const { session } = sessionWith(async () => refreshed('unused'));
  assert.deepEqual(await session.sendAs(), { epoch: 0, token: null });
});

test('while the server cannot restore the session, requests fail at once without a token', async () => {
  const { session } = sessionWith(async () => ({
    status: 'unavailable',
    retryInMs: 1000,
  }));
  const refresh = session.refresh();
  const request = session.sendAs();
  await refresh;
  await assert.rejects(request, SessionUnreachableError);
  await assert.rejects(session.sendAs(), SessionUnreachableError);
});

test('finding no session on load writes no hint', () => {
  const out: SessionState = transition(INITIAL_SESSION, { type: 'no-session' });
  assert.equal(out.status, 'signedOut');
  assert.deepEqual(sessionEffects(INITIAL_SESSION, out), {
    hint: null,
    queries: null,
    toasts: null,
  });
});

test('a background renewal has no outside effects', () => {
  const active = transition(INITIAL_SESSION, {
    type: 'signed-in',
    session: login('jwt-1'),
  });
  const renewed = transition(active, {
    type: 'refresh-settled',
    epoch: active.epoch,
    outcome: refreshed('jwt-2'),
  });
  assert.deepEqual(sessionEffects(active, renewed), {
    hint: null,
    queries: null,
    toasts: null,
  });
});

test('a request rejected after the account changed is not sent again as the new account', async () => {
  const { session } = sessionWith(async () => refreshed('jwt-bob-2'));
  session.dispatch({ type: 'signed-in', session: login('jwt-alice', 7) });
  const sent = sentAs(session.getState());
  await session.signOut(async () => undefined);
  session.dispatch({ type: 'signed-in', session: login('jwt-bob', 8) });

  assert.equal(await session.tokenForRetry(sent), null);
});

test('a request rejected after a renewal is sent again with the renewed token, without another refresh', async () => {
  let refreshes = 0;
  const { session } = sessionWith(async () => {
    refreshes += 1;
    return refreshed(`jwt-${refreshes + 1}`);
  });
  session.dispatch({ type: 'signed-in', session: login('jwt-1') });
  const sent = sentAs(session.getState());
  await session.refresh();

  assert.equal(await session.tokenForRetry(sent), 'jwt-2');
  assert.equal(refreshes, 1);
});

test('a request rejected with the current token refreshes it', async () => {
  const { session } = sessionWith(async () => refreshed('jwt-2'));
  session.dispatch({ type: 'signed-in', session: login('jwt-1') });

  assert.equal(
    await session.tokenForRetry(sentAs(session.getState())),
    'jwt-2',
  );
});

test('a renewal that comes back as another user switches accounts', () => {
  const alice = transition(INITIAL_SESSION, {
    type: 'signed-in',
    session: login('jwt-alice', 7),
  });
  const bob = transition(alice, {
    type: 'refresh-settled',
    epoch: alice.epoch,
    outcome: { status: 'refreshed', session: login('jwt-bob', 8) },
  });
  assert.notEqual(bob.epoch, alice.epoch);
  assert.deepEqual(sessionEffects(alice, bob), {
    hint: '8',
    queries: 'clear',
    toasts: 'dismiss',
  });
});

/** Two tabs of one browser, each hearing the hints the other stores. */
function twoTabs(refresh: () => Promise<RefreshOutcome>) {
  const tabs = [sessionWith(refresh).session, sessionWith(refresh).session];
  let stored: string | null = null;
  tabs.forEach((tab, i) =>
    tab.subscribe((next, prev) => {
      const { hint } = sessionEffects(prev, next);
      if (hint === null || hint === stored) return;
      stored = hint;
      followHint(tabs[1 - i], hint);
    }),
  );
  return { a: tabs[0], b: tabs[1], hint: () => stored };
}

test('a session the server ended is expired in every tab', async () => {
  const { a, b, hint } = twoTabs(async () => ({ status: 'rejected' }));
  b.dispatch({ type: 'signed-in', session: login('jwt-1') });
  a.dispatch({ type: 'signed-in', session: login('jwt-1') });
  await a.refresh();

  assert.equal(hint(), EXPIRED_HINT);
  for (const tab of [a, b]) {
    const state = tab.getState();
    assert.equal(state.status === 'signedOut' && state.expired, true);
  }
});

test('a sign-out in one tab is a plain sign-out in the others', async () => {
  const { a, b } = twoTabs(async () => refreshed('jwt-2'));
  b.dispatch({ type: 'signed-in', session: login('jwt-1') });
  a.dispatch({ type: 'signed-in', session: login('jwt-1') });
  await a.signOut(async () => undefined);

  const state = b.getState();
  assert.equal(state.status === 'signedOut' && state.expired, false);
});

test('a signed-out tab picks up a sign-in made in another', async () => {
  const pending = deferred<RefreshOutcome>();
  const { a, b, hint } = twoTabs(() => pending.promise);
  a.dispatch({ type: 'no-session' });
  b.dispatch({ type: 'no-session' });
  a.dispatch({ type: 'signed-in', session: login('jwt-1') });

  // It asks before it sends anything, and says nothing meanwhile that would
  // sign the other tab out again.
  assert.equal(b.getState().status, 'bootstrapping');
  assert.equal(hint(), '7');
  const request = b.sendAs();
  pending.resolve(refreshed('jwt-2'));
  assert.equal((await request).token, 'jwt-2');
  assert.equal(a.getState().status, 'active');
});
