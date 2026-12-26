import { useServerNow } from '@broccoli/web-sdk/api';
import { screenKey, screenParams } from '@broccoli/web-sdk/screen';
import { useMemo, useRef } from 'react';
import { useLocation } from 'react-router';

import { earlyUrls } from './feed/early.ts';
import { EarlyFeedsContext, useEarlyFeeds } from './feed/use-early-feeds.ts';
import {
  dataAgeMs,
  screensOnAir,
  useScreenFeed,
} from './feed/use-screen-feed.ts';
import { useWorkingMarks } from './feed/working.ts';
import { useFontsReady } from './fonts.ts';
import { useHeartbeat } from './heartbeat.ts';
import { useHeldData } from './held.ts';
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
  const feed = useScreenFeed(contestId, key, {
    withActivity: true,
    withNext: true,
  });
  const working = useWorkingMarks(feed.activity);
  const now = useServerNow(250);
  const fontsReady = useFontsReady();

  // What is on air: an unknown scene (a newer console's) keeps the last one
  // this screen knows, so the frame never goes blank by surprise.
  const known = useRef<SceneShot>({ scene: 'blank' });
  const shot = resolveShot(feed.show.data?.program, known.current);
  known.current = shot;

  const held = feed.show.data?.held ?? false;
  const { board, runs, ceremony } = useHeldData(held, {
    board: feed.board.data,
    runs: feed.runs.data,
    ceremony: feed.ceremony.data,
  });

  const checking = params.has('check');
  const showing = checking ? 'check' : fontsReady ? shotName(shot) : 'loading';
  const source =
    params.get('source')?.trim() || (checking ? 'check' : 'program');
  // An overlay that cannot reach the team feeds relay says so: it is this
  // machine that plays them, so the setup page and Operations hear it here.
  const relayReached = useRelayReach(
    checking || feed.keyRefused ? null : (feed.feeds.data?.relay_url ?? null),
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
  // A refused key's overlay is over: it draws nothing and asks for nothing.
  const liveKey = feed.keyRefused ? null : key;
  useHeartbeat({
    contestId,
    key: liveKey,
    kind: checking ? 'check' : 'overlay',
    source,
    showing,
    showVersion: feed.show.data?.version ?? null,
    dataAgeMs: () => dataAgeMs(feed, performance.now()),
    degraded: noRelay,
  });
  useIssueReports({ contestId, key: liveKey, source, feed, standing });

  // The feeds likely to go on air next play early, hidden. A team's screen
  // does only while screens may go on air, as one on air does.
  const screens = screensOnAir(feed, now, performance.now(), 'stream');
  const early = useEarlyFeeds(
    checking || feed.keyRefused
      ? []
      : earlyUrls(
          feed.feeds.data?.relay_url ?? null,
          contestId,
          feed.show.data?.next ?? null,
          screens,
        ),
    feed.feedToken,
  );

  if (checking) {
    return (
      <div className="bc-screen">
        <Check contestId={contestId} hasKey={key !== null} feed={feed} />
      </div>
    );
  }
  if (feed.keyRefused) return <div className="bc-screen" />;
  // The replay on air, by when it went on air: what this overlay reports
  // the end of.
  const replayAt =
    shot.scene === 'replay' ? (feed.show.data?.replay?.at_ms ?? null) : null;
  // Nothing until both faces are in, so no face swaps on air.
  if (!fontsReady || !feed.contest.data) return <div className="bc-screen" />;

  return (
    <EarlyFeedsContext value={early}>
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
        screens={screens}
        audible
        feedToken={feed.feedToken}
        slates={feed.slates}
        chatSince={feed.show.data?.on_air_at_ms ?? null}
        replay={
          replayAt === null ? null : { atMs: replayAt, call: feed.studio }
        }
        aired={feed.show.data?.aired ?? null}
        working={working}
      />
    </EarlyFeedsContext>
  );
}
