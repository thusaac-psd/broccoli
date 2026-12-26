import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  type CSSProperties,
  Fragment,
  type ReactNode,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';

import { runLook, runText, scoreText } from '../cells.ts';
import {
  type ClockView,
  contestClock,
  contestLength,
  formatClock,
  lengthParts,
} from '../clock.ts';
import type { DeliveryReader } from '../feed/deliveries.ts';
import type {
  BoardFeed,
  BoardRow,
  RunFeed,
  ScreenContest,
} from '../feed/types.ts';
import type { Pictures } from '../feed/use-screen-feed.ts';
import { clockLabelKey } from '../scenes/Bar.tsx';
import { Qr } from '../setup/Qr.tsx';
import { figuresOf, hidesTotals, placeOf, podium } from '../standing.ts';
import { ChartBlock } from './Chart.tsx';
import {
  countParts,
  countPassed,
  dayParts,
  gone,
  ringShare,
} from './countdown.ts';
import { Ring, Units } from './Countdown.tsx';
import { fitText, LEADING, roleSize } from './fit.ts';
import type { Place } from './floor.ts';
import { FloorBlock } from './FloorBlock.tsx';
import {
  EMPTY_KIT,
  type Kit,
  kitSlot,
  plateOf,
  readableColour,
  type Tone,
} from './kit.ts';
import { lookOfImage } from './look.ts';
import {
  type Block,
  CANVAS,
  type ClockMode,
  type Colour,
  isHash,
  RING_MINUTES,
  type Slate,
  SPONSOR_SECONDS,
  type SponsorLayout,
  type TypeSet,
} from './model.ts';
import { PatternBlock } from './Pattern.tsx';
import { TilesBlock } from './TilesBlock.tsx';

/** What a slate's live blocks draw from: the public feeds the overlays
    already read, under the same freeze. */
export interface SlateData {
  contest: ScreenContest;
  board: BoardFeed | null;
  runs: RunFeed | null;
  /** Server time, epoch milliseconds. */
  now: number;
  /** The moment what turns by the clock is drawn for (a page of tiles, the
      sponsor shown): `now` where left out. A held show keeps the moment the
      hold began (`useHeldTime`). */
  turn?: number;
  /** The contest's brand kit; the empty kit while it loads. */
  kit?: Kit;
  /** Where each team sits, for a floor map; null until read. */
  floor?: Place[] | null;
  /** The contest's delivery feeds, for a floor map that draws one. */
  deliveries?: DeliveryReader | null;
  /** This screen plays sound: only the program overlay does, so a test
      tone is heard on air and nowhere else. */
  audible?: boolean;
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
  const kit = data.kit ?? EMPTY_KIT;
  const bg = slate.background;
  const bgUrl =
    bg.source === 'asset' && bg.asset
      ? artwork(bg.asset)
      : bg.source === 'kit' && kit.background
        ? artwork(kit.background)
        : null;
  // A kit colour text can't be read in sets that text in paper instead.
  const frame: CSSProperties & Record<`--${string}`, string> = {
    width: CANVAS.w,
    height: CANVAS.h,
  };
  if (kit.accent) {
    frame['--bc-slate-accent'] =
      readableColour(kit, 'accent') ?? 'var(--bc-paper)';
  }
  if (kit.secondary) {
    frame['--bc-slate-secondary'] =
      readableColour(kit, 'secondary') ?? 'var(--bc-paper)';
  }
  return (
    <div className="bc-slate" data-tone={kit.tone} style={frame}>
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
      if (gone(block.props.until, contestClock(data.contest, data.now))) {
        return null;
      }
      return (
        <FitText set={block.props} text={block.props.text} block={block} />
      );
    case 'title':
      return (
        <FitText set={block.props} text={data.contest.title} block={block} />
      );
    case 'clock': {
      const { mode, style = 'digits', span, after } = block.props;
      const clock = contestClock(data.contest, data.now);
      // Past its moment a count says so, in place of a dead 00:00.
      if (countPassed(mode, clock)) {
        const words =
          after?.trim() ||
          t(
            clock.state === 'ended'
              ? 'studio.slate.clock.over'
              : 'studio.slate.clock.underWay',
          );
        return <FitText set={block.props} text={words} block={block} />;
      }
      const text = clockText(mode, clock, data);
      const colour = COLOUR[block.props.colour];
      const justify = JUSTIFY[block.props.align];
      const share = ringShare(
        mode,
        clock,
        contestLength(data.contest),
        span ?? RING_MINUTES.start,
      );
      if (style === 'ring' && share !== null) {
        return (
          <Ring
            text={text}
            share={share}
            w={block.w}
            h={block.h}
            colour={colour}
            justify={justify}
          />
        );
      }
      if (style === 'units') {
        const ms = clockMs(mode, clock, data);
        const now = new Intl.DateTimeFormat('en-GB', {
          hour: 'numeric',
          minute: 'numeric',
          hourCycle: 'h23',
        })
          .formatToParts(data.now)
          .reduce<Record<string, number>>((all, part) => {
            all[part.type] = Number(part.value);
            return all;
          }, {});
        return (
          <Units
            parts={
              ms === null
                ? dayParts(now.hour ?? 0, now.minute ?? 0)
                : countParts(ms)
            }
            w={block.w}
            h={block.h}
            colour={colour}
            justify={justify}
          />
        );
      }
      return <FitText set={block.props} text={text} block={block} figures />;
    }
    case 'image': {
      const slot = kitSlot(block.props.asset);
      const kit = data.kit ?? EMPTY_KIT;
      const picture = slot ? kit[slot] : block.props.asset;
      const url = picture && isHash(picture) ? artwork(picture) : null;
      if (!url) return null;
      // The kit's logo on a ground of its own sits on a rounded card in
      // that ground's colour, as a sponsor's does, rather than as a hard
      // rectangle.
      if (slot === 'logo' && block.props.fit === 'contain') {
        return <Logo url={url} opacity={(block.props.opacity ?? 100) / 100} />;
      }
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
              value: count(data.board?.rows.length),
              label: t('studio.slate.stats.teams'),
            };
          case 'problems':
            return {
              item,
              value: count(data.board?.problems.length),
              label: t('studio.slate.stats.problems'),
            };
          case 'length':
            return {
              item,
              value: lengthFigure(contestLength(data.contest)),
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
              <div className="bc-slate-figure-value" style={{ fontSize: size }}>
                {figure.value.map(([number, unit]) => (
                  <Fragment key={unit ?? 'count'}>
                    <b>{number}</b>
                    {unit && (
                      <span className="bc-slate-figure-unit">
                        {t(`studio.slate.stats.unit.${unit}`)}
                      </span>
                    )}
                  </Fragment>
                ))}
              </div>
              <span className="bc-slate-figure-label">{figure.label}</span>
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
      return (
        <Sponsors
          kit={data.kit ?? EMPTY_KIT}
          layout={block.props.layout}
          turnMs={(block.props.seconds ?? SPONSOR_SECONDS.start) * 1000}
          block={block}
          artwork={artwork}
          now={data.turn ?? data.now}
        />
      );
    case 'floor':
      return (
        <FloorBlock props={block.props} w={block.w} h={block.h} data={data} />
      );
    case 'tiles':
      return (
        <TilesBlock props={block.props} w={block.w} h={block.h} data={data} />
      );
    case 'chart':
      return (
        <ChartBlock
          chart={block.props.chart}
          w={block.w}
          h={block.h}
          data={data}
        />
      );
    case 'pattern':
      return (
        <PatternBlock
          pattern={block.props.pattern}
          x={block.x}
          y={block.y}
          now={data.now}
          audible={data.audible ?? false}
        />
      );
    default:
      return block satisfies never;
  }
}

/**
 * The kit's sponsor logos in order: one row, or a grid as square as the
 * block allows. A logo that fills its picture sits on a card, one that
 * would vanish on the frame on a plate; one not loaded yet keeps its place
 * empty.
 */
/**
 * A logo in the room it has, on its plate if it has one: the plate takes
 * the logo's own shape, read as it loads, as large as the room allows, so
 * it hugs the logo rather than filling the room.
 */
function Logo({
  url,
  plate = (ground) => (ground ? 'card' : undefined),
  opacity = 1,
}: {
  url: string;
  /** What the logo sits on, given the ground its picture fills its edge
      with, if any. */
  plate?: (ground: string | null) => 'card' | Tone | undefined;
  opacity?: number;
}) {
  const [look, setLook] = useState<{
    aspect: number;
    ground: string | null;
  } | null>(null);
  const sits = look ? plate(look.ground) : undefined;
  return (
    <span className="bc-slate-logo">
      <span
        className="bc-slate-plate"
        data-plate={sits}
        style={
          look
            ? {
                width: `min(100cqw, calc(100cqh * ${look.aspect}))`,
                height: 'auto',
                aspectRatio: String(look.aspect),
                ...(sits === 'card' && look.ground
                  ? { background: look.ground }
                  : {}),
              }
            : undefined
        }
      >
        <img
          src={url}
          alt=""
          style={{ opacity }}
          onLoad={(event) => {
            const image = event.currentTarget;
            if (image.naturalWidth > 0 && image.naturalHeight > 0) {
              setLook({
                aspect: image.naturalWidth / image.naturalHeight,
                ground: lookOfImage(image).ground,
              });
            }
          }}
        />
      </span>
    </span>
  );
}

/** The gap between sponsor logos, in slate pixels (`--bc-4`). */
const SPONSOR_GAP = 32;

function Sponsors({
  kit,
  layout,
  turnMs,
  block,
  artwork,
  now,
}: {
  kit: Kit;
  layout: SponsorLayout;
  /** How long a rotating block shows each logo. */
  turnMs: number;
  block: Block;
  artwork: Pictures;
  now: number;
}) {
  const count = kit.sponsors.length;
  if (count === 0) return null;
  // One at a time, turned by the server clock, so every screen shows the
  // same logo at the same moment.
  const shown =
    layout === 'rotate'
      ? [kit.sponsors[Math.floor(now / turnMs) % count]!]
      : kit.sponsors;
  let columns = layout === 'rotate' ? 1 : count;
  let style: CSSProperties = {
    gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`,
  };
  if (layout === 'grid') {
    // The column count whose square cells, a gap apart, cover the most of
    // the block; the grid then sits centred, so the gaps between logos are
    // the same across as down.
    let best = 0;
    let side = 0;
    for (let c = 1; c <= count; c++) {
      const rows = Math.ceil(count / c);
      const cell = Math.min(
        (block.w - SPONSOR_GAP * (c - 1)) / c,
        (block.h - SPONSOR_GAP * (rows - 1)) / rows,
      );
      if (cell * cell * count > best) {
        best = cell * cell * count;
        columns = c;
        side = cell;
      }
    }
    const rows = Math.ceil(count / columns);
    style = {
      gridTemplateColumns: `repeat(${columns}, ${side}px)`,
      gridTemplateRows: `repeat(${rows}, ${side}px)`,
      justifyContent: 'center',
      alignContent: 'center',
    };
  }
  return (
    <div className="bc-slate-sponsors" data-layout={layout} style={style}>
      {shown.map((sponsor) => {
        const url = artwork(sponsor.asset);
        return (
          <div
            key={sponsor.asset}
            className="bc-slate-sponsor"
            data-sponsor={sponsor.asset}
          >
            {url ? (
              <Logo
                url={url}
                plate={(ground) => plateOf(sponsor, kit.tone, ground)}
              />
            ) : null}
          </div>
        );
      })}
    </div>
  );
}

/** The time a counting clock shows, or null for the time of day: the time
    run counts whole seconds gone, so with the time left it makes the
    contest's length. */
function clockMs(
  mode: ClockMode,
  clock: ClockView,
  data: SlateData,
): number | null {
  switch (mode) {
    case 'contest':
      return Math.floor(clock.elapsedMs / 1000) * 1000;
    case 'to_start':
      return clock.state === 'before' ? clock.leftMs : 0;
    case 'to_end':
      return clock.state === 'before'
        ? clock.leftMs + contestLength(data.contest) * 1000
        : clock.leftMs;
    case 'local':
      return null;
    default:
      return mode satisfies never;
  }
}

function clockText(mode: ClockMode, clock: ClockView, data: SlateData): string {
  const ms = clockMs(mode, clock, data);
  return ms === null
    ? new Intl.DateTimeFormat(undefined, {
        hour: '2-digit',
        minute: '2-digit',
        hour12: false,
      }).format(data.now)
    : formatClock(ms);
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

/** A row of a live block, as tall as the board's, and the gap between
    rows (`screen.css`). */
const LIVE_ROW = 64;
const LIVE_GAP = 8;

/** A top team's score, else its solved count, once it has a result. */
function topFigure(row: BoardRow): string {
  const { score, solved } = figuresOf(row);
  return score !== undefined ? scoreText(score) : String(solved ?? '');
}

/** The board's top teams, the latest results, or the contest's clock, in a
    block. */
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
  const rows = Math.max(
    1,
    Math.floor((block.h + LIVE_GAP) / (LIVE_ROW + LIVE_GAP)),
  );
  switch (feed) {
    case 'top': {
      const board = data.board;
      if (!board) return null;
      if (hidesTotals(board)) {
        return (
          <p className="bc-slate-live-note">
            {t('studio.screen.board.scoresHidden')}
          </p>
        );
      }
      return (
        <ol className="bc-slate-live">
          {board.rows.slice(0, rows).map((row) => (
            <li key={row.user_id} data-top={podium(row)}>
              <span className="rank">{placeOf(row) ?? ''}</span>
              <span className="name">{row.display_name}</span>
              <b>{topFigure(row)}</b>
            </li>
          ))}
        </ol>
      );
    }
    case 'ticker': {
      const feed = data.runs;
      if (!feed) return null;
      // The feed lists the latest first.
      const latest = feed.runs
        .filter((run) => run.status === 'judged')
        .slice(0, rows);
      if (latest.length === 0 && data.board?.problem_results_hidden) {
        return (
          <p className="bc-slate-live-note">
            {t('studio.screen.board.resultsHidden')}
          </p>
        );
      }
      return (
        <ol className="bc-slate-live">
          {latest.map((run) => {
            const look = runLook(run, feed.held_back);
            return (
              <li key={run.id}>
                <span className="rank">{run.label}</span>
                <span className="name">{run.display_name}</span>
                <b className={look.kind === 'first' ? 'ok' : look.kind}>
                  {runText(t, look)}
                </b>
              </li>
            );
          })}
        </ol>
      );
    }
    case 'bar': {
      const clock = contestClock(data.contest, data.now);
      return (
        <div className="bc-slate-bar">
          <span className="lbl">{t(clockLabelKey(clock))}</span>
          {clock.state === 'ended' ? null : <b>{formatClock(clock.leftMs)}</b>}
        </div>
      );
    }
    default:
      return feed satisfies never;
  }
}

/** A contest length as "5 h" or "4 h 30 min", so it never reads as a clock. */
/** A figure's value as numbers, each with the unit it counts in, if any. */
type FigureValue = [number: string, unit: 'hours' | 'minutes' | null][];

function count(n: number | undefined): FigureValue {
  return n === undefined ? [] : [[String(n), null]];
}

/** A contest's length as hours and minutes, leaving out a part that is
    zero. */
function lengthFigure(seconds: number): FigureValue {
  const { hours, minutes } = lengthParts(seconds);
  const parts: FigureValue = [];
  if (hours > 0) parts.push([String(hours), 'hours']);
  if (minutes > 0 || hours === 0) parts.push([String(minutes), 'minutes']);
  return parts;
}
