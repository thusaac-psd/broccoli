import type {
  RefreshedSession,
  RefreshOptions,
  RefreshOutcome,
} from '@/api/refresh-session';
import type { User } from '@/auth/types';

// The browser's sign-in session, owned by one store per API client.
//
// - `bootstrapping`: a page load with the session hint set, asking the
//   server whether the refresh cookie still holds.
// - `unreachable`: the bootstrap could not ask (the server is down or
//   unreachable). Someone may well be signed in, but nobody is known, so no
//   request is sent: each fails at once, as the network would. The bootstrap
//   asks again in `retryInMs` (with backoff), and once it gets an answer
//   whatever failed meanwhile is fetched again.
// - `signedOut`: no session. Only a login leaves it, in this tab or in
//   another (which takes this one back to `bootstrapping`); a refresh never
//   does. `expired` is set when the server ended the session this browser had
//   (the refresh cookie was refused), as opposed to a sign-out or nobody
//   having signed in: the user is asked to sign in again, and comes back.
// - `active`: signed in. `refreshInMs` is when the token is renewed next: at
//   nine tenths of the lifetime the server gave it, sooner (with backoff)
//   while the server is unreachable.
//
// `epoch` counts sign-ins, sign-outs and account switches (a renewal that
// comes back as another user, because another tab signed in with the shared
// cookie). A refresh records the epoch it started in, and its outcome is
// dropped if the epoch has moved since: a refresh still in flight when the
// user signs out can never sign them back in, and one that started before a
// login cannot replace its session.
//
// The session hint, shared by every tab through localStorage, holds the
// signed-in user's id, `EXPIRED_HINT` when the server ended the session, or
// `SIGNED_OUT_HINT`. A tab that sees another id renews its own session to pick
// up the account the cookie now belongs to; a signed-out one starts over from
// `bootstrapping` for it.

/**
 * When to renew an access token the server said lives `expiresInSecs`: at
 * nine tenths of its life. The server spreads its sessions' lifetimes, so
 * sessions that signed in together renew apart. A server of the previous
 * release names no lifetime; its tokens live five minutes, renewed after
 * 4.5.
 */
function renewInMs(expiresInSecs: number | undefined): number {
  return expiresInSecs !== undefined &&
    Number.isFinite(expiresInSecs) &&
    expiresInSecs > 0
    ? expiresInSecs * 900
    : 270_000;
}

export type SessionState =
  | { status: 'bootstrapping'; epoch: number }
  | { status: 'unreachable'; epoch: number; retryInMs: number }
  | { status: 'signedOut'; epoch: number; expired: boolean }
  | {
      status: 'active';
      epoch: number;
      token: string;
      user: User;
      refreshInMs: number;
    };

export type SessionEvent =
  /** The bootstrap found no session hint: nobody signed in on this browser. */
  | { type: 'no-session' }
  | { type: 'signed-in'; session: RefreshedSession }
  /** Logout, or another tab's session ending (`expired`: by the server). */
  | { type: 'signed-out'; expired?: boolean }
  /** Another tab signed in: ask for the session its cookie now holds. */
  | { type: 'signed-in-elsewhere' }
  | { type: 'refresh-settled'; epoch: number; outcome: RefreshOutcome };

export const INITIAL_SESSION: SessionState = {
  status: 'bootstrapping',
  epoch: 0,
};

function activate(epoch: number, session: RefreshedSession): SessionState {
  const { token, id, username, display_name, roles, permissions } = session;
  return {
    status: 'active',
    epoch,
    token,
    user: { id, username, display_name, roles, permissions },
    refreshInMs: renewInMs(session.expires_in),
  };
}

/** The next state; `state` itself when `event` changes nothing. */
export function transition(
  state: SessionState,
  event: SessionEvent,
): SessionState {
  switch (event.type) {
    case 'no-session':
      return state.status === 'bootstrapping'
        ? { status: 'signedOut', epoch: state.epoch, expired: false }
        : state;
    case 'signed-in':
      return activate(state.epoch + 1, event.session);
    case 'signed-out':
      return state.status === 'signedOut'
        ? state
        : {
            status: 'signedOut',
            epoch: state.epoch + 1,
            expired: event.expired ?? false,
          };
    case 'signed-in-elsewhere':
      return state.status === 'signedOut'
        ? { status: 'bootstrapping', epoch: state.epoch + 1 }
        : state;
    case 'refresh-settled': {
      if (event.epoch !== state.epoch || state.status === 'signedOut') {
        return state;
      }
      const { outcome } = event;
      switch (outcome.status) {
        case 'refreshed':
          return activate(
            state.status === 'active' && state.user.id !== outcome.session.id
              ? state.epoch + 1
              : state.epoch,
            outcome.session,
          );
        case 'rejected':
          return { status: 'signedOut', epoch: state.epoch + 1, expired: true };
        case 'unavailable':
          return state.status === 'active'
            ? { ...state, refreshInMs: outcome.retryInMs }
            : {
                status: 'unreachable',
                epoch: state.epoch,
                retryInMs: outcome.retryInMs,
              };
      }
    }
  }
}

/** When the next background refresh is due, or null when none is. */
export function nextRefreshInMs(state: SessionState): number | null {
  switch (state.status) {
    case 'unreachable':
      return state.retryInMs;
    case 'active':
      return state.refreshInMs;
    case 'bootstrapping':
    case 'signedOut':
      return null;
  }
}

export const SIGNED_OUT_HINT = 'signed-out';

/** The server ended the session: every tab asks the user to sign in again. */
export const EXPIRED_HINT = 'expired';

/** The session hint `state` stores for every tab, or null for no word yet. */
export function sessionHint(state: SessionState): string | null {
  switch (state.status) {
    case 'active':
      return String(state.user.id);
    case 'signedOut':
      return state.expired ? EXPIRED_HINT : SIGNED_OUT_HINT;
    case 'bootstrapping':
    case 'unreachable':
      return null;
  }
}

/** Whether a stored session hint says someone is signed in. */
export function hintsSignedIn(hint: string | null): boolean {
  return hint !== null && hint !== SIGNED_OUT_HINT && hint !== EXPIRED_HINT;
}

/** Follow the session hint another tab stored (a removed one counts as a sign-out). */
export function followHint(session: Session, hint: string | null): void {
  if (!hintsSignedIn(hint)) {
    session.dispatch({ type: 'signed-out', expired: hint === EXPIRED_HINT });
    return;
  }
  const state = session.getState();
  if (state.status === 'signedOut') {
    session.dispatch({ type: 'signed-in-elsewhere' });
  } else if (state.status !== 'active' || hint === sessionHint(state)) {
    return;
  }
  void session.refresh();
}

/**
 * What a transition means outside the store. `hint` is the session hint to
 * store (shared with every tab through localStorage), `queries` what happens
 * to cached server data, `toasts` to the messages on screen.
 */
export interface SessionEffects {
  hint: string | null;
  queries: 'clear' | 'refetch' | null;
  toasts: 'dismiss' | null;
}

export function sessionEffects(
  prev: SessionState,
  next: SessionState,
): SessionEffects {
  if (next.epoch !== prev.epoch) {
    // Another account's data, or none: nothing cached may be shown again, and
    // a toast may quote what only the last account may read.
    return { hint: sessionHint(next), queries: 'clear', toasts: 'dismiss' };
  }
  if (prev.status === 'bootstrapping' && next.status === 'active') {
    // Nothing ran without the token: requests wait for the bootstrap (see
    // `Session.sendAs`).
    return { hint: sessionHint(next), queries: null, toasts: null };
  }
  if (prev.status === 'unreachable' && next.status === 'active') {
    // Every request failed unsent meanwhile: ask again, with the token.
    return { hint: sessionHint(next), queries: 'refetch', toasts: null };
  }
  return { hint: null, queries: null, toasts: null };
}

export type SessionListener = (next: SessionState, prev: SessionState) => void;

export interface Session {
  getState: () => SessionState;
  /** Listeners run synchronously on every state change. */
  subscribe: (listener: SessionListener) => () => void;
  /**
   * The session a request goes out in, once a started bootstrap has settled
   * who is signed in (at once when none is under way). Every request waits
   * for it, so none is sent without the token a restored session is about to
   * have, and none answers as the wrong viewer. While the server cannot
   * restore the session it rejects with `SessionUnreachableError`: the
   * request fails as the network would, unsent. Without an `AuthProvider`
   * (the root error page) no bootstrap starts and nothing waits.
   */
  sendAs: () => Promise<SentAs>;
  dispatch: (event: SessionEvent) => void;
  /**
   * Exchange the refresh cookie for a new token. Resolves to that token when
   * it renewed the current session, else null (signed out meanwhile, the
   * server unreachable, or the session rejected). Never signs anyone in.
   */
  refresh: (options?: RefreshOptions) => Promise<string | null>;
  /**
   * The token to send again a request that was sent as `sent` and rejected
   * as expired, or null when it must not be sent again: the session it was
   * sent in has ended (signed out, or another account signed in), or no
   * renewed token could be had. A token the session renewed meanwhile is
   * returned as it is, without rotating the cookie again.
   */
  tokenForRetry: (sent: SentAs) => Promise<string | null>;
  /**
   * Sign out now, then run `revoke` (the logout request) once no refresh is
   * rotating the cookie, so it revokes the cookie the browser ends up with.
   */
  signOut: (revoke: () => Promise<unknown>) => Promise<void>;
}

/**
 * A request was not sent: the server could not be asked whether the session
 * on this browser still holds, so nobody is known to send it as.
 */
export class SessionUnreachableError extends Error {
  constructor() {
    super('The server is unreachable: the session could not be restored');
    this.name = 'SessionUnreachableError';
  }
}

/** The session a request was sent in, and the token it carried. */
export interface SentAs {
  epoch: number;
  token: string | null;
}

export function sentAs(state: SessionState): SentAs {
  return { epoch: state.epoch, token: accessToken(state) };
}

/**
 * What code outside the auth providers may see of the session: its state and
 * its changes, never a way to change it.
 */
export type SessionView = Pick<Session, 'getState' | 'subscribe'>;

export interface SessionDeps {
  /** The one shared refresh (see `refresh-session.ts`). */
  refresh: (options?: RefreshOptions) => Promise<RefreshOutcome>;
  /** Runs `run` once no refresh is rotating the cookie. */
  withSettledCookie: <T>(run: () => Promise<T>) => Promise<T>;
}

export function createSession(deps: SessionDeps): Session {
  let state = INITIAL_SESSION;
  const listeners = new Set<SessionListener>();

  const dispatch = (event: SessionEvent) => {
    const prev = state;
    const next = transition(prev, event);
    if (next === prev) return;
    state = next;
    listeners.forEach((listener) => listener(next, prev));
  };

  let bootstrapStarted = false;

  const refresh = async (options?: RefreshOptions) => {
    const { epoch, status } = state;
    if (status === 'signedOut') return null;
    if (status === 'bootstrapping') bootstrapStarted = true;
    const outcome = await deps.refresh(options);
    dispatch({ type: 'refresh-settled', epoch, outcome });
    return outcome.status === 'refreshed' &&
      state.status === 'active' &&
      state.epoch === epoch
      ? state.token
      : null;
  };

  const subscribe = (listener: SessionListener) => {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  };

  const settled = (): Promise<SessionState> =>
    state.status !== 'bootstrapping' || !bootstrapStarted
      ? Promise.resolve(state)
      : new Promise((resolve) => {
          const unsubscribe = subscribe((next) => {
            if (next.status === 'bootstrapping') return;
            unsubscribe();
            resolve(next);
          });
        });

  return {
    getState: () => state,
    subscribe,
    async sendAs() {
      const current = await settled();
      if (current.status === 'unreachable') throw new SessionUnreachableError();
      return sentAs(current);
    },
    dispatch,
    refresh,
    async tokenForRetry(sent) {
      if (state.epoch !== sent.epoch) return null;
      const current = accessToken(state);
      if (current !== null && current !== sent.token) return current;
      return refresh();
    },
    async signOut(revoke) {
      dispatch({ type: 'signed-out' });
      await deps.withSettledCookie(revoke);
    },
  };
}

/** The token requests carry, if signed in. */
export function accessToken(state: SessionState): string | null {
  return state.status === 'active' ? state.token : null;
}
