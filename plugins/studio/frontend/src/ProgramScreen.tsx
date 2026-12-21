import { useServerNow } from '@broccoli/web-sdk/api';
import { screenKey, screenParams } from '@broccoli/web-sdk/screen';
import { useMemo, useRef } from 'react';
import { useLocation } from 'react-router';

import type { BoardFeed, CeremonyFeed, RunFeed } from './feed/types.ts';
import {
  dataAgeMs,
  screensOnAir,
  useScreenFeed,
} from './feed/use-screen-feed.ts';
import { useWorkingMarks } from './feed/working.ts';
import { useFontsReady } from './fonts.ts';
import { useHeartbeat } from './heartbeat.ts';
import { useRelayReach } from './relay-reach.ts';
import { Check } from './scenes/Check.tsx';
import { resolveShot, type SceneShot } from './shot.ts';
import { ShotFrame, shotName } from './ShotFrame.tsx';
import { useIssueReports } from './use-issue-reports.ts';

/**
 * The program overlay: what the director has on air, drawn over the
 * broadcast's video at 1920×1080 with a transparent background. OBS opens
 * it as a browser source at `/screen/contests/{id}/program#key=bk_…`;
 * `#lang=` picks its language, `#source=` names it in the studio's list of
 * sources, and `#check` shows what it found instead of the show, reporting
 * itself as a check card so it never stands in for a program overlay.
 */
export function ProgramScreen() {
  // The host matches the page by its pattern but passes no params: the
  // contest comes from the address.
  const { pathname } = useLocation();
  const contestId = Number(/\/contests\/(\d+)\//.exec(pathname)?.[1]);
  const params = useMemo(() => screenParams(), []);
  const key = screenKey(params);
  const feed = useScreenFeed(contestId, key, { withActivity: true });
  const working = useWorkingMarks(feed.activity);
  const now = useServerNow(250);
  const fontsReady = useFontsReady();

  // What is on air: an unknown scene (a newer console's) keeps the last one
  // this screen knows, so the frame never goes blank by surprise.
  const known = useRef<SceneShot>({ scene: 'blank' });
  const shot = resolveShot(feed.show.data?.program, known.current);
  known.current = shot;

  // A held show keeps the contest data it had when the hold began; the
  // clock still runs. A screen that opens while the show is held has no
  // such data, so it keeps the first it reads.
  const held = feed.show.data?.held ?? false;
  const pinned = useRef<{
    board: BoardFeed | null;
    runs: RunFeed | null;
    ceremony: CeremonyFeed | null;
  }>({ board: null, runs: null, ceremony: null });
  const hold = <T,>(kept: T | null, now: T | null) =>
    held ? (kept ?? now) : now;
  pinned.current = {
    board: hold(pinned.current.board, feed.board.data),
    runs: hold(pinned.current.runs, feed.runs.data),
    ceremony: hold(pinned.current.ceremony, feed.ceremony.data),
  };
  const { board, runs, ceremony } = pinned.current;

  const checking = params.has('check');
  const showing = checking ? 'check' : fontsReady ? shotName(shot) : 'loading';
  const source =
    params.get('source')?.trim() || (checking ? 'check' : 'program');
  // An overlay that cannot reach the team feeds relay says so: it is this
  // machine that plays them, so the setup page and Operations hear it here.
  const relayReached = useRelayReach(
    checking ? null : (feed.feeds.data?.relay_url ?? null),
  );
  const noRelay = relayReached === false;
  // Team pictures that keep failing leave plates and cards without them:
  // Operations hears which, by count and status.
  const picturesFailing = feed.picturesFailing;
  const standing = useMemo(
    () => [
      ...(noRelay
        ? [{ condition: 'relay', summary: 'Team feeds relay unreachable' }]
        : []),
      ...(picturesFailing
        ? [{ condition: 'pictures', summary: picturesFailing }]
        : []),
    ],
    [noRelay, picturesFailing],
  );
  useHeartbeat({
    contestId,
    key,
    kind: checking ? 'check' : 'overlay',
    source,
    showing,
    showVersion: feed.show.data?.version ?? null,
    dataAgeMs: () => dataAgeMs(feed, performance.now()),
    degraded: noRelay,
  });
  useIssueReports({ contestId, key, source, feed, standing });

  if (checking) {
    return (
      <div className="bc-screen">
        <Check contestId={contestId} hasKey={key !== null} feed={feed} />
      </div>
    );
  }
  // The replay on air, by when it went on air: what this overlay reports
  // the end of.
  const replayAt =
    shot.scene === 'replay' ? (feed.show.data?.replay?.at_ms ?? null) : null;
  // Nothing until both faces are in, so no face swaps on air.
  if (!fontsReady || !feed.contest.data) return <div className="bc-screen" />;

  return (
    <ShotFrame
      shot={shot}
      contest={feed.contest.data}
      board={board}
      runs={runs}
      ceremony={ceremony}
      pictures={feed.pictures}
      now={now}
      held={held}
      pinnedRun={feed.show.data?.pinned_run ?? null}
      teamRuns={feed.teamRuns}
      feeds={feed.feeds.data}
      screens={screensOnAir(feed, now, performance.now(), 'stream')}
      audible
      feedToken={feed.feedToken}
      slates={feed.slates}
      chatSince={feed.show.data?.on_air_at_ms ?? null}
      replay={replayAt === null ? null : { atMs: replayAt, call: feed.studio }}
      aired={feed.show.data?.aired ?? null}
      working={working}
    />
  );
}
