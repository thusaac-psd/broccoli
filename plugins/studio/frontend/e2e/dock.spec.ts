import { createHash } from 'node:crypto';

import {
  ErrorReply,
  expect,
  mockApi,
  type MockRoute,
  NOW,
  type Page,
  test,
  type WebSocketRoute,
} from '../../../../packages/web/e2e/api';
import type { Show } from '../src/contract.gen';
import { show } from './data';
import { keyOf, studio } from './studio';

// The dock inside OBS: it signs in to OBS's own WebSocket server, switches
// OBS to the scene that goes with each take, says how the stream stands and
// reloads an overlay that went silent. OBS is played here by a fake server
// that answers as obs-websocket 5 does.

const KEY = keyOf('overlay', 'dock');
const PAGE = `/screen/contests/1/dock#key=${KEY}&source=dock%40obs-main`;
const PASSWORD = 'obs-pass';
const OVERLAY_URL = `http://venue.lan/screen/contests/1/program#key=${KEY}&source=program%40obs-main`;

const b64 = (text: string) =>
  createHash('sha256').update(text).digest('base64');

interface Stream {
  outputActive: boolean;
  outputReconnecting: boolean;
  outputSkippedFrames: number;
  outputTotalFrames: number;
  outputBytes: number;
}

/** OBS, as the dock sees it through obs-websocket. */
class FakeObs {
  password = PASSWORD;
  program = 'Program';
  scenes = ['Program', 'Studio', 'Check card'];
  canvas = { baseWidth: 1920, baseHeight: 1080 };
  fps = 60;
  overlaySettings: Record<string, unknown> = { url: OVERLAY_URL };
  stream: Stream = {
    outputActive: false,
    outputReconnecting: false,
    outputSkippedFrames: 0,
    outputTotalFrames: 0,
    outputBytes: 0,
  };
  readonly cuts: string[] = [];
  readonly pressed: { inputName: string; propertyName: string }[] = [];
  private socket: WebSocketRoute | null = null;

  async attach(page: Page) {
    await page.routeWebSocket('ws://127.0.0.1:4455', (ws) => {
      this.socket = ws;
      ws.onMessage((raw) => this.receive(ws, String(raw)));
      ws.send(
        JSON.stringify({
          op: 0,
          d: {
            rpcVersion: 1,
            authentication: { salt: 'salt', challenge: 'challenge' },
          },
        }),
      );
    });
  }

  private receive(ws: WebSocketRoute, raw: string) {
    const { op, d } = JSON.parse(raw) as {
      op: number;
      d: Record<string, unknown>;
    };
    if (op === 1) {
      if (d.authentication !== b64(b64(`${this.password}salt`) + 'challenge')) {
        void ws.close({ code: 4009, reason: 'Authentication failed.' });
        return;
      }
      ws.send(JSON.stringify({ op: 2, d: { negotiatedRpcVersion: 1 } }));
      return;
    }
    if (op !== 6) return;
    const request = d as {
      requestType: string;
      requestId: string;
      requestData?: Record<string, unknown>;
    };
    const answer = (responseData: Record<string, unknown> = {}) =>
      ws.send(
        JSON.stringify({
          op: 7,
          d: {
            requestType: request.requestType,
            requestId: request.requestId,
            requestStatus: { result: true, code: 100 },
            responseData,
          },
        }),
      );
    switch (request.requestType) {
      case 'GetSceneList':
        answer({
          currentProgramSceneName: this.program,
          scenes: this.scenes.map((sceneName, i) => ({
            sceneName,
            sceneIndex: this.scenes.length - 1 - i,
          })),
        });
        return;
      case 'SetCurrentProgramScene': {
        const name = String(request.requestData?.sceneName);
        this.cuts.push(name);
        this.program = name;
        answer();
        ws.send(
          JSON.stringify({
            op: 5,
            d: {
              eventType: 'CurrentProgramSceneChanged',
              eventData: { sceneName: name },
            },
          }),
        );
        return;
      }
      case 'GetStreamStatus':
        // Live: 60 frames and 1.5 MB more on each read, two seconds apart
        // as the dock reads it: 6000 kbps.
        if (this.stream.outputActive) {
          this.stream = {
            ...this.stream,
            outputTotalFrames: this.stream.outputTotalFrames + 60,
            outputBytes: this.stream.outputBytes + 1_500_000,
          };
        }
        answer({ ...this.stream });
        return;
      case 'GetVideoSettings':
        answer({
          ...this.canvas,
          outputWidth: this.canvas.baseWidth,
          outputHeight: this.canvas.baseHeight,
          fpsNumerator: this.fps,
          fpsDenominator: 1,
        });
        return;
      case 'GetInputList':
        answer({
          inputs: [
            { inputName: 'Broccoli overlay', inputKind: 'browser_source' },
          ],
        });
        return;
      case 'GetInputSettings':
        answer({ inputSettings: { ...this.overlaySettings } });
        return;
      case 'PressInputPropertiesButton':
        this.pressed.push(
          request.requestData as { inputName: string; propertyName: string },
        );
        answer();
        return;
      default:
        answer();
    }
  }

  /** OBS cuts by hand, as the director clicking a scene in OBS. */
  cutByHand(name: string) {
    this.program = name;
    this.socket?.send(
      JSON.stringify({
        op: 5,
        d: {
          eventType: 'CurrentProgramSceneChanged',
          eventData: { sceneName: name },
        },
      }),
    );
  }
}

async function open(page: Page, routes: MockRoute[] = []) {
  await page.setViewportSize({ width: 360, height: 900 });
  const obs = new FakeObs();
  await obs.attach(page);
  const posted: { url: string; body: Record<string, unknown> }[] = [];
  page.on('request', (request) => {
    if (request.method() === 'POST' && request.url().includes('/broadcast/'))
      posted.push({ url: request.url(), body: request.postDataJSON() });
  });
  const unanswered = await mockApi(page, 'guest', {
    plugins: ['studio'],
    pluginRoutes: routes,
  });
  await page.goto(PAGE);
  return { obs, posted, unanswered };
}

/** Signs the dock in to OBS with its password. */
async function signIn(page: Page) {
  await expect(
    page.getByText('OBS asks for its WebSocket password'),
  ).toBeVisible();
  await page.getByLabel('WebSocket server password').fill('wrong');
  await page.getByRole('button', { name: 'Connect' }).click();
  await expect(page.getByText('OBS refused the password')).toBeVisible();
  await page.getByLabel('WebSocket server password').fill(PASSWORD);
  await page.getByRole('button', { name: 'Connect' }).click();
  await expect(page.getByText('Connected to OBS')).toBeVisible();
}

test.describe('OBS dock', () => {
  test('signs in to OBS once, then each take switches OBS to its scene, and a cut made in OBS stays until the next take', async ({
    page,
  }) => {
    let program = show('board');
    let version = 1;
    const { obs } = await open(page, [
      studio('GET /show', () => ({ ...program, version })),
    ]);
    await signIn(page);
    // The collection's scenes are found by name.
    await expect(page.locator('[data-scene="board"]')).toHaveText('Program');
    await expect(page.locator('[data-scene="lower-third"]')).toHaveText(
      'Studio',
    );
    await expect(page.locator('[data-scene="blank"]')).toHaveText('Studio');
    // Opening the dock cuts nothing.
    expect(obs.cuts).toEqual([]);

    program = show('lower-third', { name: 'Prof. Wang' });
    version = 2;
    await page.clock.runFor(4_000);
    await expect.poll(() => obs.cuts).toEqual(['Studio']);

    // The director cuts to a camera in OBS; a preview edit moves the
    // version but takes nothing, so OBS stays.
    obs.scenes = [...obs.scenes, 'Hall camera'];
    obs.cutByHand('Hall camera');
    program = { ...program, preview: { scene: 'board', params: {} } };
    version = 3;
    await page.clock.runFor(4_000);
    expect(obs.cuts).toEqual(['Studio']);

    program = { ...show('board'), version: 4 };
    version = 4;
    await page.clock.runFor(4_000);
    await expect.poll(() => obs.cuts).toEqual(['Studio', 'Program']);

    // The password is kept: a reload signs in by itself.
    await page.reload();
    await expect(page.getByText('Connected to OBS')).toBeVisible();
  });

  test('the same password, or an empty field, tries OBS again and keeps the password', async ({
    page,
  }) => {
    const { obs } = await open(page);
    obs.password = 'another';
    const field = page.getByLabel('WebSocket server password');
    const connect = page.getByRole('button', { name: 'Connect' });
    const kept = () =>
      page.evaluate(() =>
        localStorage.getItem('broccoli.studio.dock.obs-password'),
      );
    await field.fill(PASSWORD);
    await connect.click();
    await expect(page.getByText('OBS refused the password')).toBeVisible();
    // OBS is set to the password typed: the same one now goes through.
    obs.password = PASSWORD;
    await connect.click();
    await expect(page.getByText('Connected to OBS')).toBeVisible();

    obs.password = 'another';
    await page.reload();
    await expect(page.getByText('OBS refused the password')).toBeVisible();
    obs.password = PASSWORD;
    await connect.click();
    await expect(page.getByText('Connected to OBS')).toBeVisible();
    expect(await kept()).toBe(PASSWORD);
  });

  test('a danmaku that comes off leaves a cut made in OBS alone', async ({
    page,
  }) => {
    const chat = { name: 'Ada', text: 'AC!' };
    let program = show('board', { chat });
    let version = 1;
    const { obs } = await open(page, [
      studio('GET /show', () => ({ ...program, version })),
    ]);
    await signIn(page);
    obs.scenes = [...obs.scenes, 'Hall camera'];
    obs.cutByHand('Hall camera');
    program = show('board');
    version = 2;
    await page.clock.runFor(4_000);
    await expect(page.getByText('OBS: Hall camera')).toBeVisible();
    expect(obs.cuts).toEqual([]);
  });

  for (const [what, before, after] of [
    [
      'a page of the standings',
      show('board', { page: 0 }),
      show('board', { page: 1 }),
    ],
    [
      'a slate updated on air',
      show('slate', { slate: 7, version: 1 }),
      show('slate', { slate: 7, version: 2 }),
    ],
  ] as const) {
    test(`${what} leaves a cut made in OBS alone`, async ({ page }) => {
      let program: Show = before;
      let version = 1;
      const { obs } = await open(page, [
        studio('GET /show', () => ({ ...program, version })),
      ]);
      await signIn(page);
      obs.scenes = [...obs.scenes, 'Hall camera'];
      obs.cutByHand('Hall camera');
      program = after;
      version = 2;
      await page.clock.runFor(4_000);
      await expect(page.getByText('OBS: Hall camera')).toBeVisible();
      expect(obs.cuts).toEqual([]);
    });
  }

  test('a replay is named in the page’s words and has an OBS scene of its own', async ({
    page,
  }) => {
    await open(page, [studio('GET /show', () => show('replay', { team: 1 }))]);
    await signIn(page);
    await expect(page.getByText(/On air: Replay/)).toBeVisible();
    await expect(page.locator('[data-scene="replay"]')).toHaveText('Program');
  });

  test('a scene can be left to the director, and following can be paused', async ({
    page,
  }) => {
    let program = show('board');
    let version = 1;
    const { obs } = await open(page, [
      studio('GET /show', () => ({ ...program, version })),
    ]);
    await signIn(page);
    await page.locator('[data-scene="lower-third"]').click();
    await page.getByRole('option', { name: 'Leave OBS as it is' }).click();
    program = show('lower-third');
    version = 2;
    await page.clock.runFor(4_000);
    expect(obs.cuts).toEqual([]);

    await page.getByRole('switch', { name: 'Follow the console' }).click();
    await expect(page.getByText('OBS stays where you put it.')).toBeVisible();
    program = show('blank');
    version = 3;
    await page.clock.runFor(4_000);
    expect(obs.cuts).toEqual([]);

    // OBS and the air now differ, and the dock says so beside the fix.
    const apart = page.getByText('OBS is not on the scene for what is on air');
    await expect(apart).toBeVisible();
    await page.getByRole('button', { name: 'Match now' }).click();
    await expect.poll(() => obs.cuts).toEqual(['Studio']);
    await expect(apart).toBeHidden();
  });

  test('says how the stream stands and tells Operations when it reconnects, by its heartbeat and a report', async ({
    page,
  }) => {
    const { obs, posted } = await open(page, [
      studio('GET /show', () => show('board')),
    ]);
    await signIn(page);
    await expect(page.getByText('Not streaming')).toBeVisible();
    // Off says so, for Operations to alert on in a contest.
    await page.clock.runFor(3_000);
    await expect
      .poll(
        () =>
          posted.findLast((p) => p.url.endsWith('/broadcast/heartbeat'))?.body,
      )
      .toMatchObject({ streaming: false });

    obs.stream = { ...obs.stream, outputActive: true };
    await page.clock.runFor(6_000);
    await expect(page.getByText('Live · 6000 kbps')).toBeVisible();
    await page.clock.runFor(3_000);
    await expect
      .poll(
        () =>
          posted.findLast((p) => p.url.endsWith('/broadcast/heartbeat'))?.body,
      )
      .toMatchObject({
        kind: 'dock',
        source: 'dock@obs-main',
        showing: 'stream live 6000 kbps',
        streaming: true,
      });

    obs.stream = { ...obs.stream, outputReconnecting: true };
    await page.clock.runFor(2_000);
    await expect(page.getByText('Reconnecting')).toBeVisible();
    await page.clock.runFor(3_000);
    await expect
      .poll(
        () =>
          posted.findLast((p) => p.url.endsWith('/broadcast/heartbeat'))?.body,
      )
      .toMatchObject({ streaming: false });
    await page.clock.runFor(6_000);
    await expect
      .poll(() =>
        posted.filter(
          (p) =>
            p.url.endsWith('/broadcast/issues') &&
            p.body.condition === 'stream',
        ),
      )
      .toHaveLength(1);
    expect(posted.every((p) => !JSON.stringify(p.body).includes(KEY))).toBe(
      true,
    );
  });

  /** The health of this contest's sources; `away` answers as a server
      that is down. */
  function health(state: {
    program: 'live' | 'silent';
    away: boolean;
    reads: number;
  }) {
    const entry = (source: string, health: string) => ({
      source,
      kind: source.startsWith('dock') ? 'dock' : 'overlay',
      health,
      release: 'studio@1',
      last_seen_at: new Date(NOW).toISOString(),
    });
    return [
      'GET',
      /^\/contests\/1\/broadcast\/health$/,
      () =>
        ++state.reads && state.away
          ? new ErrorReply(503, { code: 'UNAVAILABLE', message: 'away' })
          : {
              sources: [
                entry('dock@obs-main', 'live'),
                entry('program@obs-main', state.program),
                entry('program@obs-backup', 'silent'),
              ],
            },
    ] satisfies MockRoute;
  }

  /** Lets the dock read health `count` more times, 5 s apart. */
  async function rounds(page: Page, state: { reads: number }, count: number) {
    for (let i = 0; i < count; i++) {
      const before = state.reads;
      await page.clock.runFor(5_000);
      await expect.poll(() => state.reads).toBeGreaterThan(before);
    }
  }

  test('warns when the OBS canvas is not the 1920x1080 the collection is laid out on, and tells Operations', async ({
    page,
  }) => {
    const { obs, posted } = await open(page, [
      studio('GET /show', () => show('board')),
    ]);
    obs.canvas = { baseWidth: 2560, baseHeight: 1440 };
    await signIn(page);
    const warning = page.getByTestId('dock-canvas');
    await expect(warning).toContainText("OBS's base canvas is 2560×1440");
    await expect
      .poll(
        () =>
          posted.find(
            (p) =>
              p.url.endsWith('/broadcast/issues') &&
              p.body.condition === 'canvas',
          )?.body,
      )
      .toMatchObject({ summary: 'OBS canvas 2560x1440, not 1920x1080' });
    // Set right in OBS: the next read clears the warning.
    obs.canvas = { baseWidth: 1920, baseHeight: 1080 };
    await page.clock.runFor(11_000);
    await expect(warning).toHaveCount(0);
  });

  test('warns when OBS or the overlay draws under the 60 frames a second the motion is planned for, and tells Operations', async ({
    page,
  }) => {
    const { obs, posted } = await open(page, [
      studio('GET /show', () => show('board')),
    ]);
    obs.fps = 30;
    obs.overlaySettings = { url: OVERLAY_URL, fps_custom: true, fps: 30 };
    await signIn(page);
    const warning = page.getByTestId('dock-frame-rate');
    await expect(warning).toContainText("OBS's frame rate is 30");
    await expect(warning).toContainText('Broccoli overlay');
    await expect
      .poll(
        () =>
          posted.find(
            (p) =>
              p.url.endsWith('/broadcast/issues') &&
              p.body.condition === 'frame-rate',
          )?.body,
      )
      .toMatchObject({
        summary: 'Drawn under 60 fps: OBS 30 fps and Broccoli overlay 30 fps',
      });
    // OBS at 60, the overlay still at its own 30.
    obs.fps = 60;
    await page.clock.runFor(11_000);
    await expect(warning).not.toContainText("OBS's frame rate");
    await expect(warning).toContainText('Broccoli overlay');
    // The overlay following OBS's rate: nothing left to say.
    obs.overlaySettings = { url: OVERLAY_URL, fps_custom: false };
    await page.clock.runFor(11_000);
    await expect(warning).toHaveCount(0);
  });

  test('reloads an overlay silent in OBS, once and then with a growing wait, and says so', async ({
    page,
  }) => {
    const state = { program: 'silent' as const, away: false, reads: 0 };
    const { obs, posted } = await open(page, [
      studio('GET /show', () => show('board')),
      health(state),
    ]);
    await signIn(page);
    await expect.poll(() => state.reads).toBe(1);
    // Silent in reads 5 s apart: not before three of them span 20 s.
    await rounds(page, state, 3);
    expect(obs.pressed).toEqual([]);
    await rounds(page, state, 1);
    await expect
      .poll(() => obs.pressed)
      .toEqual([
        { inputName: 'Broccoli overlay', propertyName: 'refreshnocache' },
      ]);
    await expect(
      page.getByText(/^Broccoli overlay: silent \d+ s, reloaded/),
    ).toBeVisible();
    await expect
      .poll(() => posted.find((p) => p.url.endsWith('/broadcast/issues'))?.body)
      .toMatchObject({ source: 'program@obs-main', condition: 'reloaded' });
    // Still silent: not again before the wait is over. The backup is in
    // another OBS and never reloaded here.
    await rounds(page, state, 4);
    expect(obs.pressed).toHaveLength(1);
  });

  test('a server away for a minute, then back, reloads nothing', async ({
    page,
  }) => {
    const state: { program: 'live' | 'silent'; away: boolean; reads: number } =
      { program: 'live', away: false, reads: 0 };
    const { obs } = await open(page, [
      studio('GET /show', () => show('board')),
      health(state),
    ]);
    await signIn(page);
    await expect.poll(() => state.reads).toBe(1);
    state.away = true;
    await rounds(page, state, 12);
    // Back: the overlays, retrying slowly, read silent for a while yet.
    state.away = false;
    state.program = 'silent';
    await rounds(page, state, 5);
    state.program = 'live';
    await rounds(page, state, 2);
    expect(obs.pressed).toEqual([]);
  });

  test('without a key it asks for the address from the setup and talks to no OBS', async ({
    page,
  }) => {
    await mockApi(page, 'guest', { plugins: ['studio'] });
    let asked = false;
    await page.routeWebSocket('ws://127.0.0.1:4455', () => {
      asked = true;
    });
    await page.goto('/screen/contests/1/dock');
    await expect(page.getByText(/opens with the overlays’ key/)).toBeVisible();
    await page.clock.runFor(5_000);
    expect(asked).toBe(false);
  });
});
