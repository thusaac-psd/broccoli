// Plays one team feed from the media relay over WHEP: one receive-only
// RTCPeerConnection, no library. A feed that fails, drops or stops sending
// frames is dropped and asked for again, sooner at first, then every ten
// seconds, for as long as the slot is on screen. A hidden page draws no
// frames, so while it is hidden nothing is judged stalled and nothing is
// asked for again; it picks up when the page shows again.

/** Which of a team's feeds. */
export type FeedKind = 'cam' | 'screen';

/**
 * Which feeds a shot plays of each of its teams: `main` in the team's big
 * slot, and with `cam` its webcam in a small one. A team's screen plays only
 * while `screens` may go on air, and a webcam is never beside itself.
 */
export function shotFeeds(
  scene: 'team' | 'split',
  view: 'cam' | 'both' | undefined,
  screens: boolean,
): { main: FeedKind; cam: boolean } {
  if (!screens || view === 'cam') return { main: 'cam', cam: false };
  return { main: 'screen', cam: scene === 'team' || view === 'both' };
}

/** The small copy of a feed that the console's feed wall plays. */
export type ThumbKind = 'cam-thumb' | 'screen-thumb';

/** What a slot shows: still asking, playing, or between tries. */
export type FeedState = 'connecting' | 'playing' | 'down';

/** The waits between tries, then the wait for every try after. */
export const RETRY_MS = [1_000, 2_000, 5_000] as const;
export const RETRY_LAST_MS = 10_000;
/** A feed that shows no new frame for this long is asked for again. */
export const STALL_MS = 5_000;
/** The longest an offer waits for the relay's answer, past the 4 s the relay
    waits for a cold feed: a relay that takes the offer and says nothing is
    asked again. */
export const ANSWER_MS = 10_000;
/** The longest an offer waits for its ICE candidates. */
const GATHER_MS = 1_000;
/** Once it has one, it waits this much longer for the rest: a machine's own
    addresses come together, and a browser may take seconds to say there are
    no more. An offer with an address missing, or with none the relay can
    reach, still connects: the browser tries each of its addresses against
    the relay's, and the relay answers the one it hears from. */
const GATHER_REST_MS = 50;

/** With on-demand feeds a cold full feed comes up within a second or so of
    being asked for: an on-air player asks again this often for its first
    `FAST_FOR_MS`, then on the waits above. */
export const FAST_RETRY_MS = 250;
export const FAST_FOR_MS = 3_000;

/**
 * Waits for the addresses `peer`'s offer carries: until the browser says it
 * has them all, `GATHER_REST_MS` past the first, or `GATHER_MS` in all.
 * With `whole`, the first does not cut the wait short.
 */
function gathered(peer: RTCPeerConnection, whole: boolean): Promise<void> {
  return new Promise((resolve) => {
    if (peer.iceGatheringState === 'complete') return resolve();
    let timer = setTimeout(resolve, GATHER_MS);
    const done = () => {
      clearTimeout(timer);
      resolve();
    };
    peer.onicecandidate = ({ candidate }) => {
      if (!candidate) return done();
      if (whole) return;
      peer.onicecandidate = null;
      clearTimeout(timer);
      timer = setTimeout(resolve, GATHER_REST_MS);
    };
    peer.onicegatheringstatechange = () => {
      if (peer.iceGatheringState === 'complete') done();
    };
  });
}

/** The wait before try `attempt` (0 for the first retry). */
export function retryDelay(attempt: number): number {
  return RETRY_MS[attempt] ?? RETRY_LAST_MS;
}

/**
 * The WHEP address of user `userId`'s `kind` feed in contest `contestId`:
 * by user id, which never changes and needs no escaping.
 */
export function feedUrl(
  relay: string,
  contestId: number,
  userId: number,
  kind: FeedKind | ThumbKind,
): string {
  return `${relay}/c${contestId}/u${userId}/${kind}/whep`;
}

/**
 * The address of the small copy of the feed at `url`, which the machine
 * sends all the time; `url` itself when it names no full feed.
 */
export function smallCopyOf(url: string): string {
  return url.replace(/\/(cam|screen)\/whep$/, '/$1-thumb/whep');
}

/**
 * Plays `url` into `video`, reporting each change of state, until the
 * returned stop is called. Each ask carries the feed token `token` hands
 * out as a bearer token, as WHEP sends one; never in the address, which
 * the relay and every proxy log.
 */
export function playWhep(
  url: string,
  video: HTMLVideoElement,
  onState: (state: FeedState) => void,
  token: () => Promise<string | null> = () => Promise.resolve(null),
  /** Ask again every `FAST_RETRY_MS` for the first `FAST_FOR_MS`: a player
      on air, where a cold feed warms within a second. */
  fast = false,
  /** Called while the picture is still in `video`, just before a feed that
      dropped or stalled is cleared from it: a player on air keeps it. */
  onLeave?: () => void,
): () => void {
  const begun = performance.now();
  let stopped = false;
  let attempt = 0;
  let pc: RTCPeerConnection | null = null;
  let session: string | null = null;
  let bearer: string | null = null;
  // The relay answered this try, and it has not played.
  let answered = false;
  // A try the relay answered never played: from then on each offer waits
  // for all of this machine's addresses.
  let whole = false;
  const authorised = (headers: Record<string, string> = {}) =>
    bearer ? { ...headers, Authorization: `Bearer ${bearer}` } : headers;
  let retry: ReturnType<typeof setTimeout> | undefined;
  let watchdog: ReturnType<typeof setTimeout> | undefined;

  // The relay frees the session at once rather than when it times out.
  const end = (url: string) =>
    void fetch(url, { method: 'DELETE', headers: authorised() }).catch(
      () => {},
    );

  const close = () => {
    clearTimeout(watchdog);
    pc?.close();
    pc = null;
    video.srcObject = null;
    if (session) end(session);
    session = null;
  };
  const again = () => {
    if (stopped) return;
    if (answered) whole = true;
    onLeave?.();
    close();
    onState('down');
    if (document.hidden) return;
    const early = fast && performance.now() - begun < FAST_FOR_MS;
    retry = setTimeout(connect, early ? FAST_RETRY_MS : retryDelay(attempt));
    if (!early) attempt += 1;
  };
  // Each new frame puts off the stall.
  const alive = () => {
    clearTimeout(watchdog);
    if (!document.hidden) watchdog = setTimeout(again, STALL_MS);
  };
  const onVisibility = () => {
    if (stopped) return;
    if (document.hidden) {
      clearTimeout(watchdog);
      clearTimeout(retry);
      return;
    }
    // Shown again: a feed still up gets a fresh stall window; one that
    // dropped is asked for at once.
    if (pc) {
      alive();
    } else {
      attempt = 0;
      void connect();
    }
  };
  document.addEventListener('visibilitychange', onVisibility);
  const watchFrames = (peer: RTCPeerConnection) => {
    const onFrame = () => {
      if (stopped || pc !== peer) return;
      alive();
      video.requestVideoFrameCallback(onFrame);
    };
    video.requestVideoFrameCallback(onFrame);
  };

  async function connect() {
    if (stopped) return;
    onState('connecting');
    answered = false;
    const peer = new RTCPeerConnection();
    pc = peer;
    peer.addTransceiver('video', { direction: 'recvonly' });
    peer.ontrack = (event) => {
      video.srcObject = event.streams[0] ?? new MediaStream([event.track]);
    };
    peer.onconnectionstatechange = () => {
      if (pc !== peer) return;
      if (
        peer.connectionState === 'failed' ||
        peer.connectionState === 'closed'
      )
        again();
    };
    video.onplaying = () => {
      if (pc !== peer) return;
      attempt = 0;
      answered = false;
      onState('playing');
      alive();
    };
    try {
      await peer.setLocalDescription(await peer.createOffer());
      await gathered(peer, whole);
      bearer = await token();
      if (pc !== peer) return;
      // The page hid while the offer was readied: it asks nothing until it
      // shows again, which connects afresh.
      if (document.hidden) {
        close();
        onState('down');
        return;
      }
      const giveUp = new AbortController();
      const timer = setTimeout(() => giveUp.abort(), ANSWER_MS);
      let answer: string;
      try {
        const response = await fetch(url, {
          method: 'POST',
          headers: authorised({ 'Content-Type': 'application/sdp' }),
          body: peer.localDescription?.sdp ?? '',
          signal: giveUp.signal,
        });
        if (!response.ok) throw new Error(`WHEP ${response.status}`);
        const location = response.headers.get('Location');
        const made = location ? new URL(location, url).toString() : null;
        if (pc !== peer) {
          // Answered after this slot stopped or asked again: nobody plays
          // the session.
          if (made) end(made);
          return;
        }
        session = made;
        answer = await response.text();
      } finally {
        clearTimeout(timer);
      }
      if (pc !== peer) return;
      answered = true;
      await peer.setRemoteDescription({ type: 'answer', sdp: answer });
      watchFrames(peer);
      // A feed that never plays is asked for again too.
      alive();
    } catch {
      if (pc === peer) again();
    }
  }

  if (!document.hidden) void connect();
  return () => {
    stopped = true;
    document.removeEventListener('visibilitychange', onVisibility);
    clearTimeout(retry);
    close();
  };
}
