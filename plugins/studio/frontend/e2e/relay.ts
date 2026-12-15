import type { Page } from '../../../../packages/web/e2e/api';

/**
 * The media relay: refuses the first `refuse` offers, then answers each
 * with a peer in the page that sends a painted canvas, as a real relay
 * would send a team's feed.
 */
export async function serveRelay(
  page: Page,
  relay: string,
  key: string,
  refuse = Number.POSITIVE_INFINITY,
) {
  const offers: { path: string; keyed: boolean; bearer: string | null }[] = [];
  const cors = {
    'Access-Control-Allow-Origin': '*',
    'Access-Control-Allow-Methods': 'POST, DELETE',
    'Access-Control-Allow-Headers': 'Content-Type, Authorization',
    'Access-Control-Expose-Headers': 'Location',
  };
  await page.route(`${relay}/**`, async (route, request) => {
    if (request.method() !== 'POST') {
      return route.fulfill({ status: 204, headers: cors });
    }
    offers.push({
      path: new URL(request.url()).pathname,
      keyed:
        request.url().includes(key) || 'x-broadcast-key' in request.headers(),
      bearer: request.headers()['authorization'] ?? null,
    });
    if (offers.length <= refuse) {
      return route.fulfill({ status: 503, headers: cors });
    }
    const answer = await page.evaluate(async (offer) => {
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
      const stream = canvas.captureStream(25);
      const peer = new RTCPeerConnection();
      for (const track of stream.getTracks()) peer.addTrack(track, stream);
      await peer.setRemoteDescription({ type: 'offer', sdp: offer });
      await peer.setLocalDescription(await peer.createAnswer());
      await new Promise<void>((done) => {
        if (peer.iceGatheringState === 'complete') return done();
        peer.onicegatheringstatechange = () => {
          if (peer.iceGatheringState === 'complete') done();
        };
      });
      return peer.localDescription!.sdp;
    }, request.postData() ?? '');
    return route.fulfill({
      status: 201,
      headers: {
        ...cors,
        'Content-Type': 'application/sdp',
        Location: `/session/${offers.length}`,
      },
      body: answer,
    });
  });
  return offers;
}
