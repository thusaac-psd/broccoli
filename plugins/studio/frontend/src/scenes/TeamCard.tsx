import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Swap, useKept } from '@broccoli/web-sdk/motion';
import type { ReactNode } from 'react';

import {
  boardCell,
  cellDecimals,
  MINUS,
  runLook,
  runText,
  scoreText,
} from '../cells.ts';
import type { BoardFeed, BoardRow, RunFeed } from '../feed/types.ts';
import type { Pictures, TeamRuns } from '../feed/use-screen-feed.ts';
import { useTeamRuns } from '../feed/use-team-runs.ts';
import { hasResult, isScored, placeOf } from '../standing.ts';
import { freezeAt, timelineMarks } from '../timeline.ts';

/** The column the card fills: from the frame's top to above the bar. */
const COLUMN_PX = 1080 - 48 - (64 + 24 + 48);
const PHOTO_PX = 270;
const IDENTITY_PX = 192;
const TILE_PX = 80;
const TILE_GAP_PX = 8;
const TILES_PER_LINE = 7;
const TILE_W_PX = 56;
const PROBLEMS_PAD_PX = 32;
const RUNS_HEAD_PX = 48;
/** The timeline strip under the problems. */
const TIMELINE_PX = 48;
const RUN_PX = 64;
/** At most this many runs: the card is about the team, not a ticker. */
const MOST_RUNS = 4;

/** The team `userId` on the board, if it is there. */
export function teamOf(board: BoardFeed, userId: number): BoardRow | null {
  return board.rows.find((row) => row.user_id === userId) ?? null;
}

/** How many of the team's runs fit under the rest of the card. */
export function runsThatFit(problems: number, photo: boolean): number {
  const lines = Math.max(1, Math.ceil(problems / TILES_PER_LINE));
  const used =
    (photo ? PHOTO_PX : 0) +
    IDENTITY_PX +
    PROBLEMS_PAD_PX +
    TIMELINE_PX +
    lines * TILE_PX +
    (lines - 1) * TILE_GAP_PX +
    RUNS_HEAD_PX;
  return Math.max(
    0,
    Math.min(MOST_RUNS, Math.floor((COLUMN_PX - used) / RUN_PX)),
  );
}

interface Props {
  board: BoardFeed;
  row: BoardRow;
  runs: RunFeed | null;
  pictures: Pictures;
  /** The team's own runs, read for its timeline. */
  teamRuns?: TeamRuns;
  /** The contest's length in seconds, the timeline's span. */
  lengthSeconds: number;
  /** The frame is held: the team's runs stay as they are. */
  held?: boolean;
  /** The team's webcam, drawn where the photo stands. */
  webcam?: ReactNode;
  /** Draws no picture at the top: beside a replay, where a second picture
      of the team would read as a live camera. */
  bare?: boolean;
}

/**
 * One team, in the frame's right column beside its screen and webcam: the
 * team photo where the webcam goes, then rank, name, school and logo,
 * members, the problem row and the team's latest runs. Drawn from the
 * public board and run feed only, so a held result stays held: a held cell
 * shows its held tries, with the tries rejected before the hold beside its
 * label.
 */
export function TeamCard({
  board,
  row,
  runs,
  pictures,
  teamRuns,
  lengthSeconds,
  held = false,
  webcam,
  bare = false,
}: Props) {
  const { t } = useTranslation();
  const own = useTeamRuns(teamRuns, row.user_id, held);
  // Until the team's own runs are read, the latest runs stand in.
  const history = own ?? runs;
  const photo = bare ? null : pictures(row.photo_hash);
  const logo = pictures(row.logo_hash);
  const scored = isScored(board);
  const fit = runsThatFit(
    board.problems.length,
    photo !== null || (!bare && webcam !== undefined),
  );
  const mine = (history?.runs ?? []).filter(
    (run) => run.user_id === row.user_id,
  );
  const recent = mine.slice(0, fit);
  const kept = useKept(recent, (run) => run.id);
  const heldBack = history?.held_back ?? false;
  const marks = timelineMarks(mine, heldBack, lengthSeconds);
  const freeze = freezeAt(board.holds_from_seconds, lengthSeconds);

  return (
    <div className={`panel tc${row.disqualified ? ' out' : ''}`}>
      {bare ? null : webcam ? (
        <div className="photo cam">{webcam}</div>
      ) : photo ? (
        <img className="photo" src={photo} alt="" />
      ) : null}
      <div className={placeOf(row) !== undefined ? 'id' : 'id bare'}>
        {placeOf(row) !== undefined ? (
          <div className="rank">
            <div className="lbl">{t('studio.screen.board.rank')}</div>
            <div className="v">
              <Swap value={placeOf(row)} />
            </div>
          </div>
        ) : null}
        <div className="txt">
          <div className="name">{row.display_name}</div>
          {row.organization || logo ? (
            <div className="school">
              {logo ? <img className="logo" src={logo} alt="" /> : null}
              <span>{row.organization ?? ''}</span>
            </div>
          ) : null}
          {row.members && row.members.length > 0 ? (
            <div className="members">{row.members.join(' · ')}</div>
          ) : null}
          <div className="score">
            {!hasResult(row) ? null : scored ? (
              <span>
                {t('studio.screen.board.score')}{' '}
                <b>
                  <Swap value={scoreText(row.score ?? 0)} />
                </b>
              </span>
            ) : (
              <>
                <span>
                  {t('studio.screen.board.solved')}{' '}
                  <b>
                    <Swap value={row.solved ?? 0} />
                  </b>
                </span>
                <span>
                  {t('studio.screen.board.penalty')}{' '}
                  <b>
                    <Swap value={row.penalty_minutes ?? 0} />
                  </b>
                </span>
              </>
            )}
            {board.held_back ? (
              <span className="frozen">{t('studio.screen.board.held')}</span>
            ) : null}
          </div>
        </div>
      </div>
      {board.problem_results_hidden ? (
        <div className="withheld">{t('studio.screen.board.resultsHidden')}</div>
      ) : (
        <div className="problems">
          {board.problems.map((problem, j) => {
            const cell = row.cells[j];
            const look = cell ? boardCell(cell, cellDecimals(TILE_W_PX)) : null;
            const before =
              cell?.status === 'pending' && (cell.rejected ?? 0) > 0
                ? cell.rejected
                : null;
            return (
              <div key={problem.id} className="tile">
                <div className="l">
                  {problem.label}
                  {before !== null ? <i>{MINUS + before}</i> : null}
                </div>
                <div className={`cell ${look ? look.kind : 'none'}`}>
                  <Swap value={look?.sign} />
                </div>
              </div>
            );
          })}
        </div>
      )}
      {/* No track before the team's first run: a bare freeze shade on an
          empty track says nothing. The track opens when the first lands. */}
      <div className={`reveal${marks.length > 0 ? ' open' : ''}`}>
        <div>
          <div
            className="timeline"
            data-testid={marks.length > 0 ? 'timeline' : undefined}
          >
            <div className="track">
              {/* Always drawn, so the freeze shade grows in from the end
                of the track and shrinks back into it. */}
              <div
                className={`freeze${freeze === null ? ' off' : ''}`}
                style={{ left: freeze ?? '100%' }}
              />
              {marks.map((mark) => (
                <div
                  key={mark.id}
                  className={`mark cell ${mark.kind}`}
                  style={{ left: mark.x }}
                />
              ))}
            </div>
          </div>
        </div>
      </div>
      {/* The latest runs open in place with the first, and close once the
          last has left. */}
      <div className={`reveal${kept.length > 0 ? ' open' : ''}`}>
        <div>
          <div className="runs">
            <div className="head">{t('studio.screen.team.runs')}</div>
            {kept.map(({ item: run, arrived, leaving, gone }) => {
              const look = runLook(run, heldBack);
              return (
                <div
                  key={run.id}
                  className={`item${leaving ? ' out' : arrived ? ' new' : ''}`}
                  aria-hidden={leaving || undefined}
                  onAnimationEnd={(event) => {
                    if (leaving && event.target === event.currentTarget) gone();
                  }}
                >
                  <div className={`cell ${look.kind}`}>{run.label}</div>
                  <div
                    className={`what${look.kind === 'ok' || look.kind === 'first' ? ' ok' : ''}`}
                  >
                    <Swap value={runText(t, look)} />
                  </div>
                  <div className="at">
                    {t('studio.screen.team.minute', {
                      minute: Math.floor(run.contest_seconds / 60),
                    })}
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      </div>
    </div>
  );
}

/** The mark of a team at work on its screen, drawn over the top corner of
    its feed: solid and squared, as the freeze's. */
export function WorkingMark() {
  const { t } = useTranslation();
  return (
    <span className="working" data-testid="working-mark">
      {t('studio.screen.team.working')}
    </span>
  );
}
