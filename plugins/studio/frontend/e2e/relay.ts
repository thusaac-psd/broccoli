import type { Page } from '../../../../packages/web/e2e/api';

/**
 * The media relay: refuses the first `refuse` offers, or each whose path
 * `refuse` says to, then answers each with a peer in the page that sends a
 * painted canvas, as a real relay would send a team's feed.
 */
export async function serveRelay(
  page: Page,
  relay: string,
  key: string,
  refuse: number | ((path: string) => boolean) = Number.POSITIVE_INFINITY,
  /** The offer as it reaches the relay, for what the network does to it. */
  arrives: (offer: string) => string = (offer) => offer,
) {
  const offers: { path: string; keyed: boolean; bearer: string | null }[] = [];
  const cors = {
    'Access-Control-Allow-Origin': '*',
    'Access-Control-Allow-Methods': 'POST, DELETE',
    'Access-Control-Allow-Headers': 'Content-Type, Authorization',
    'Access-Control-Expose-Headers': 'Location',
  };
  await page.route(`${relay}/**`, async (route, request) => {
    if (request.method() === 'DELETE') {
      // The session's peer goes with it.
      const session = new URL(request.url()).pathname;
      await page
        .evaluate((id) => {
          const relay = (window as RelayWindow).__fakeRelay;
          relay?.peers.get(id)?.close();
          relay?.peers.delete(id);
        }, session)
        .catch(() => {});
      return route.fulfill({ status: 204, headers: cors });
    }
    if (request.method() !== 'POST') {
      return route.fulfill({ status: 204, headers: cors });
    }
    offers.push({
      path: new URL(request.url()).pathname,
      keyed:
        request.url().includes(key) || 'x-broadcast-key' in request.headers(),
      bearer: request.headers()['authorization'] ?? null,
    });
    const refused =
      typeof refuse === 'number'
        ? offers.length <= refuse
        : refuse(offers.at(-1)!.path);
    if (refused) {
      return route.fulfill({ status: 503, headers: cors });
    }
    const session = `/session/${offers.length}`;
    const answer = await page.evaluate(
      async ({ offer, session }) => {
        // One painted canvas feeds every answer: a page clock the checks
        // install runs each timer as its own task, so a painter per offer
        // would leave the clock further behind with every tile that plays.
        const host = window as RelayWindow;
        if (!host.__fakeRelay) {
          const canvas = document.createElement('canvas');
          canvas.width = 320;
          canvas.height = 180;
          const paint = canvas.getContext('2d')!;
          let hue = 0;
          setInterval(() => {
            hue = (hue + 7) % 360;
            paint.fillStyle = `hsl(${hue} 70% 50%)`;
            paint.fillRect(0, 0, 320, 180);
          }, 40);
          host.__fakeRelay = {
            stream: canvas.captureStream(25),
            peers: new Map(),
          };
        }
        const { stream, peers } = host.__fakeRelay;
        const peer = new RTCPeerConnection();
        peers.set(session, peer);
        for (const track of stream.getTracks()) peer.addTrack(track, stream);
        await peer.setRemoteDescription({ type: 'offer', sdp: offer });
        const found = new Promise<void>((done) => {
          peer.onicecandidate = () => done();
        });
        await peer.setLocalDescription(await peer.createAnswer());
        // Answered with its first address: a browser may not say it has
        // them all until it is connected, which waits for this answer.
        await found;
        return peer.localDescription!.sdp;
      },
      {
        offer: arrives(request.postData() ?? ''),
        session,
      },
    );
    return route.fulfill({
      status: 201,
      headers: {
        ...cors,
        'Content-Type': 'application/sdp',
        Location: session,
      },
      body: answer,
    });
  });
  return offers;
}

/** The page's fake relay: the one stream it sends, and each session's
    peer. */
type RelayWindow = Window & {
  __fakeRelay?: {
    stream: MediaStream;
    peers: Map<string, RTCPeerConnection>;
  };
};
