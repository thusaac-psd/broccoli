import { useTranslation } from '@broccoli/web-sdk/i18n';

import type { ScreenFeed, Source } from '../feed/use-screen-feed.ts';

type Mark = 'ok' | 'no' | 'wait';
const GLYPH: Record<Mark, string> = { ok: '✓', no: '✗', wait: '…' };

/** How a read stands: answered, refused with a status, or not yet. */
function readMark(source: Source<unknown>): Mark {
  if (source.failed !== null) return 'no';
  return source.okAt === null ? 'wait' : 'ok';
}

/**
 * What the screen found, for whoever sets up OBS (`#check`): the page, the
 * key, the language, the server, the stream and each read. It never shows
 * the key itself.
 */
export function Check({
  contestId,
  hasKey,
  feed,
}: {
  contestId: number;
  hasKey: boolean;
  feed: ScreenFeed;
}) {
  const { t, locale } = useTranslation();
  const show = feed.show;
  const refused =
    show.failed === 401 || show.failed === 403 || show.failed === 404;
  const keyMark: Mark = !hasKey ? 'no' : refused ? 'no' : readMark(show);
  const reached =
    feed.contest.okAt !== null ||
    (feed.contest.failed ?? 0) > 0 ||
    show.okAt !== null;
  const failed = (source: Source<unknown>) =>
    source.failed === null
      ? ''
      : source.failed === 0
        ? t('studio.screen.check.unreachable')
        : t('studio.screen.check.status', { status: source.failed });

  const lines: { mark: Mark; label: string; value: string }[] = [
    {
      mark: Number.isInteger(contestId) && contestId > 0 ? 'ok' : 'no',
      label: t('studio.screen.check.page'),
      value: t('studio.screen.check.contest', { id: contestId }),
    },
    {
      mark: keyMark,
      label: t('studio.screen.check.key'),
      value: !hasKey
        ? t('studio.screen.check.noKey')
        : refused
          ? t('studio.screen.check.keyRefused')
          : keyMark === 'ok'
            ? t('studio.screen.check.keyAccepted')
            : failed(show),
    },
    { mark: 'ok', label: t('studio.screen.check.language'), value: locale },
    {
      mark: reached ? 'ok' : feed.contest.failed === 0 ? 'no' : 'wait',
      label: t('studio.screen.check.server'),
      value: reached ? t('studio.screen.check.reached') : failed(feed.contest),
    },
    {
      mark: feed.live === 'live' ? 'ok' : 'wait',
      label: t('studio.screen.check.stream'),
      value:
        feed.live === 'live'
          ? t('studio.screen.check.live')
          : t('studio.screen.check.polling'),
    },
    {
      mark: readMark(feed.board),
      label: t('studio.screen.check.board'),
      value: feed.board.data
        ? t('studio.screen.check.teams', { teams: feed.board.data.rows.length })
        : failed(feed.board),
    },
    {
      mark: readMark(feed.runs),
      label: t('studio.screen.check.runs'),
      value: feed.runs.data
        ? t('studio.screen.check.runCount', {
            runs: feed.runs.data.runs.length,
          })
        : failed(feed.runs),
    },
  ];
  return (
    <div className="check">
      <div className="h">{t('studio.screen.check.head')}</div>
      {lines.map((line) => (
        <div key={line.label} className={`line ${line.mark}`}>
          <div className="m">{GLYPH[line.mark]}</div>
          <div>{line.label}</div>
          <div className="v">{line.value}</div>
        </div>
      ))}
    </div>
  );
}
