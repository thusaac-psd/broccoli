import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  type CSSProperties,
  type ReactNode,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';

import {
  type ClockView,
  contestClock,
  contestLength,
  formatClock,
} from '../clock.ts';
import type { BoardFeed, RunFeed, ScreenContest } from '../feed/types.ts';
import type { Pictures } from '../feed/use-screen-feed.ts';
import { Qr } from '../setup/Qr.tsx';
import { fitText, LEADING, roleSize } from './fit.ts';
import {
  type Block,
  CANVAS,
  type Colour,
  isHash,
  type Slate,
  type TypeSet,
} from './model.ts';

/** What a slate's live blocks draw from: the public feeds the overlays
    already read, under the same freeze. */
export interface SlateData {
  contest: ScreenContest;
  board: BoardFeed | null;
  runs: RunFeed | null;
  /** Server time, epoch milliseconds. */
  now: number;
}

interface Props extends SlateData {
  slate: Slate;
  /** The contest's broadcast pictures, by hash, once loaded. */
  artwork: Pictures;
}

/** A colour role as the theme draws it. */
const COLOUR: Record<Colour, string> = {
  paper: 'var(--bc-paper)',
  muted: 'var(--bc-paper-2)',
  accent: 'var(--bc-slate-accent)',
  secondary: 'var(--bc-slate-secondary)',
  white: '#ffffff',
  black: '#000000',
};

const JUSTIFY = { start: 'flex-start', center: 'center', end: 'flex-end' };

/**
 * One slate as a 1920×1080 frame: the background, then each block in list
 * order, so the last is on top. A block that names nothing to draw (a kit
 * slot the contest left empty, a picture since deleted) draws nothing,
 * never a broken image. The overlay draws it full size; the console and
 * the editor draw this same frame scaled.
 */
export function SlateCanvas({ slate, artwork, ...data }: Props) {
  const bg = slate.background;
  const bgUrl = bg.source === 'asset' && bg.asset ? artwork(bg.asset) : null;
  return (
    <div className="bc-slate" style={{ width: CANVAS.w, height: CANVAS.h }}>
      {bgUrl ? (
        <img
          className="bc-slate-bg"
          src={bgUrl}
          alt=""
          style={{ objectFit: bg.fit }}
        />
      ) : null}
      {slate.blocks.map((block) =>
        block.hidden ? null : (
          <div
            key={block.id}
            className="bc-slate-block"
            data-block={block.id}
            style={{
              left: block.x,
              top: block.y,
              width: block.w,
              height: block.h,
            }}
          >
            <BlockBody block={block} artwork={artwork} data={data} />
          </div>
        ),
      )}
    </div>
  );
}

function BlockBody({
  block,
  artwork,
  data,
}: {
  block: Block;
  artwork: Pictures;
  data: SlateData;
}): ReactNode {
  const { t } = useTranslation();
  switch (block.kind) {
    case 'text':
      return (
        <FitText set={block.props} text={block.props.text} block={block} />
      );
    case 'title':
      return (
        <FitText set={block.props} text={data.contest.title} block={block} />
      );
    case 'clock': {
      const clock = contestClock(data.contest, data.now);
      return (
        <FitText
          set={block.props}
          text={clockText(block.props.mode, clock, data)}
          block={block}
          figures
        />
      );
    }
    case 'image': {
      const url = isHash(block.props.asset) ? artwork(block.props.asset) : null;
      if (!url) return null;
      return (
        <img
          src={url}
          alt=""
          className="bc-slate-image"
          style={{
            objectFit: block.props.fit,
            opacity: (block.props.opacity ?? 100) / 100,
          }}
        />
      );
    }
    case 'stats': {
      const figures = block.props.items.map((item) => {
        switch (item) {
          case 'teams':
            return {
              item,
              value: data.board ? String(data.board.rows.length) : '',
              label: t('studio.slate.stats.teams'),
            };
          case 'problems':
            return {
              item,
              value: data.board ? String(data.board.problems.length) : '',
              label: t('studio.slate.stats.problems'),
            };
          case 'length':
            return {
              item,
              value: formatClock(contestLength(data.contest) * 1000),
              label: t('studio.slate.stats.length'),
            };
          default:
            return item satisfies never;
        }
      });
      const size = roleSize(block.props.role, block.props.step);
      return (
        <div
          className="bc-slate-stats"
          style={{
            justifyContent: JUSTIFY[block.props.align],
            color: COLOUR[block.props.colour],
          }}
        >
          {figures.map((figure) => (
            <div key={figure.item} className="bc-slate-figure">
              <b style={{ fontSize: size }}>{figure.value}</b>
              <span>{figure.label}</span>
            </div>
          ))}
        </div>
      );
    }
    case 'qr':
      return (
        <div className="bc-slate-qr">
          <Qr
            text={block.props.url}
            label={block.props.url}
            size={Math.min(block.w, block.h)}
          />
        </div>
      );
    case 'live':
      return <LiveBlock feed={block.props.feed} block={block} data={data} />;
    case 'sponsors':
      // The brand kit's sponsor logos: none until the contest sets a kit.
      return null;
    default:
      return block satisfies never;
  }
}

/** The text a clock block shows. */
function clockText(
  mode: 'contest' | 'to_start' | 'to_end' | 'local',
  clock: ClockView,
  data: SlateData,
): string {
  switch (mode) {
    case 'contest':
      return formatClock(clock.leftMs);
    case 'to_start':
      return formatClock(clock.state === 'before' ? clock.leftMs : 0);
    case 'to_end':
      return formatClock(
        clock.state === 'before'
          ? clock.leftMs + contestLength(data.contest) * 1000
          : clock.leftMs,
      );
    case 'local':
      return new Intl.DateTimeFormat(undefined, {
        hour: '2-digit',
        minute: '2-digit',
        hour12: false,
      }).format(data.now);
    default:
      return mode satisfies never;
  }
}

/**
 * `text` set in its role, shrunk until it fits its block, never below the
 * floor; text that still does not fit ends with an ellipsis.
 */
function FitText({
  set,
  text,
  block,
  figures = false,
}: {
  set: TypeSet;
  text: string;
  block: Block;
  figures?: boolean;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const start = roleSize(set.role, set.step);
  const [fitted, setFitted] = useState({
    size: start,
    clamp: null as number | null,
  });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => {
      const fits = (size: number) => {
        el.style.fontSize = `${size}px`;
        el.style.webkitLineClamp = '';
        el.classList.remove('clamped');
        return el.scrollHeight <= block.h + 1 && el.scrollWidth <= block.w + 1;
      };
      const next = fitText(fits, start, block.h);
      // Set here as well as through React: a later measure (once the faces
      // load) clears what React set and leaves the same state behind.
      el.style.fontSize = `${next.size}px`;
      el.style.webkitLineClamp = next.clamp ? String(next.clamp) : '';
      el.classList.toggle('clamped', next.clamp !== null);
      setFitted(next);
    };
    measure();
    // The broadcast faces can land after the first layout.
    let live = true;
    void document.fonts?.ready.then(() => {
      if (live) measure();
    });
    return () => {
      live = false;
    };
  }, [text, start, block.w, block.h]);
  const style: CSSProperties = {
    fontSize: fitted.size,
    lineHeight: LEADING,
    fontWeight:
      set.weight === 'bold' ? 'var(--bc-weight-strong)' : 'var(--bc-weight)',
    color: COLOUR[set.colour],
    textAlign: set.align,
    justifyContent: JUSTIFY[set.align],
    fontFeatureSettings: figures ? 'var(--bc-figures)' : undefined,
  };
  return (
    <div
      ref={ref}
      className={fitted.clamp ? 'bc-slate-text clamped' : 'bc-slate-text'}
      data-role={set.role}
      style={fitted.clamp ? { ...style, WebkitLineClamp: fitted.clamp } : style}
    >
      {text}
    </div>
  );
}

/** A row of a live block, as tall as the board's. */
const LIVE_ROW = 64;

/** The board's top teams, the latest results, or the clock, in a block. */
function LiveBlock({
  feed,
  block,
  data,
}: {
  feed: 'bar' | 'ticker' | 'top';
  block: Block;
  data: SlateData;
}) {
  const { t } = useTranslation();
  const rows = Math.max(1, Math.floor(block.h / LIVE_ROW));
  switch (feed) {
    case 'top': {
      const board = data.board;
      if (!board) return null;
      return (
        <ol className="bc-slate-live">
          {board.rows.slice(0, rows).map((row) => (
            <li key={row.user_id}>
              <span className="rank">{row.rank ?? ''}</span>
              <span className="name">{row.display_name}</span>
              <b>{row.score ?? row.solved ?? ''}</b>
            </li>
          ))}
        </ol>
      );
    }
    case 'ticker': {
      const runs = data.runs?.runs.filter((run) => run.status === 'judged');
      if (!runs) return null;
      return (
        <ol className="bc-slate-live">
          {runs
            .slice(-rows)
            .reverse()
            .map((run) => (
              <li key={run.id}>
                <span className="rank">{run.label}</span>
                <span className="name">{run.display_name}</span>
                <b className={run.accepted ? 'ok' : 'no'}>
                  {run.accepted ? '+' : '-'}
                </b>
              </li>
            ))}
        </ol>
      );
    }
    case 'bar': {
      const clock = contestClock(
        data.contest,
        data.now,
        data.board?.holds_from_seconds,
      );
      return (
        <div className="bc-slate-bar">
          <span className="lbl">
            {data.board?.held_back
              ? t('studio.screen.bar.held')
              : t('studio.screen.bar.left')}
          </span>
          <b>{formatClock(clock.leftMs)}</b>
        </div>
      );
    }
    default:
      return feed satisfies never;
  }
}
