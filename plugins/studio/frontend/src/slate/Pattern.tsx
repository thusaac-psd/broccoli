import { serverNow } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useEffect, useRef, useState } from 'react';

import { CANVAS, type Pattern } from './model.ts';

/** A test pattern for checking the picture and the sound before air. */
export function PatternBlock({
  pattern,
  x,
  y,
  now,
  audible,
}: {
  pattern: Pattern;
  /** Where the block sits on the frame: the safe area is the frame's. */
  x: number;
  y: number;
  /** Server time, epoch milliseconds. */
  now: number;
  /** This screen plays the tone: the program overlay alone does. */
  audible: boolean;
}) {
  switch (pattern) {
    case 'bars':
      return <Bars />;
    case 'safe':
      return <Safe x={x} y={y} />;
    case 'tone':
      return <Tone now={now} audible={audible} />;
    case 'grid':
      return <PixelGrid x={x} y={y} />;
    case 'sync':
      return <Sync />;
    case 'motion':
      return <Motion />;
    default:
      return pattern satisfies never;
  }
}

/** The top row of 75% bars, left to right. */
const TOP = [
  '#bfbfbf',
  '#bfbf00',
  '#00bfbf',
  '#00bf00',
  '#bf00bf',
  '#bf0000',
  '#0000bf',
];
/** The thin row under it: each top bar's opposite, or black. */
const MIDDLE = [
  '#0000bf',
  '#131313',
  '#bf00bf',
  '#131313',
  '#00bfbf',
  '#131313',
  '#bfbfbf',
];
/** The bottom row, as fractions of the width: -I, white, +Q, black, then
    the three steps either side of black for setting the black level. */
const BOTTOM: [string, number][] = [
  ['#00214c', 5 / 28],
  ['#ffffff', 5 / 28],
  ['#32006a', 5 / 28],
  ['#131313', 5 / 28],
  ['#090909', 1 / 21],
  ['#131313', 1 / 21],
  ['#1d1d1d', 1 / 21],
  ['#131313', 1 / 7],
];

/** Colour bars at 75%, in the layout every monitor knows. */
function Bars() {
  const { t } = useTranslation();
  return (
    <div className="bc-pattern-bars" data-pattern="bars">
      <div style={{ flex: 67 }}>
        {TOP.map((colour) => (
          <i key={colour} style={{ flex: 1, background: colour }} />
        ))}
      </div>
      <div style={{ flex: 8 }}>
        {MIDDLE.map((colour, i) => (
          <i key={i} style={{ flex: 1, background: colour }} />
        ))}
      </div>
      <div style={{ flex: 25 }}>
        {BOTTOM.map(([colour, share], i) => (
          <i key={i} style={{ flex: share, background: colour }} />
        ))}
      </div>
      <span className="bc-pattern-note">{t('studio.slate.pattern.bars')}</span>
    </div>
  );
}

const TEAL = '#25a893';
const VIOLET = '#9d82ff';

/** The frame's action-safe (93%) and title-safe (90%) areas, each named
    inside the title-safe one in its own colour, a grid, a centre cross and
    a circle that is round only when the picture's shape is right. Drawn on
    the frame, whatever the block's place. */
function Safe({ x, y }: { x: number; y: number }) {
  const { t } = useTranslation();
  const { w, h } = CANVAS;
  const area = (share: number) => ({
    x: (w * (1 - share)) / 2,
    y: (h * (1 - share)) / 2,
    width: w * share,
    height: h * share,
  });
  const action = area(0.93);
  const title = area(0.9);
  const lines = [];
  for (let gx = 120; gx < w; gx += 120) {
    lines.push(<line key={`x${gx}`} x1={gx} x2={gx} y1={0} y2={h} />);
  }
  for (let gy = 120; gy < h; gy += 120) {
    lines.push(<line key={`y${gy}`} x1={0} x2={w} y1={gy} y2={gy} />);
  }
  return (
    <svg
      className="bc-pattern-safe"
      data-pattern="safe"
      width={w}
      height={h}
      viewBox={`0 0 ${w} ${h}`}
      style={{ left: -x, top: -y }}
      aria-hidden
    >
      <g className="grid">{lines}</g>
      <rect
        x={2}
        y={2}
        width={w - 4}
        height={h - 4}
        fill="none"
        stroke="var(--bc-paper)"
        strokeWidth={4}
      />
      <rect
        {...action}
        fill="none"
        stroke={TEAL}
        strokeWidth={3}
        strokeDasharray="16 10"
      />
      <rect {...title} fill="none" stroke={VIOLET} strokeWidth={3} />
      <text
        x={title.x + title.width - 16}
        y={title.y + 44}
        textAnchor="end"
        fill={TEAL}
      >
        {t('studio.slate.pattern.actionSafe')}
      </text>
      <text x={title.x + 16} y={title.y + 44} fill={VIOLET}>
        {t('studio.slate.pattern.titleSafe')}
      </text>
      <circle
        cx={w / 2}
        cy={h / 2}
        r={400}
        fill="none"
        stroke="var(--bc-paper-2)"
        strokeWidth={3}
      />
      <g stroke="var(--bc-paper)" strokeWidth={3}>
        <line x1={w / 2 - 60} x2={w / 2 + 60} y1={h / 2} y2={h / 2} />
        <line x1={w / 2} x2={w / 2} y1={h / 2 - 60} y2={h / 2 + 60} />
      </g>
      <text
        x={w / 2}
        y={title.y + title.height - 24}
        textAnchor="middle"
        fill="var(--bc-paper-2)"
      >
        {t('studio.slate.pattern.round')}
      </text>
    </svg>
  );
}

/** The tone: 1 kHz at -18 dBFS, the broadcast alignment level. */
const TONE_HZ = 1000;
const TONE_DBFS = -18;
/** How long each step of the left, right, both cycle lasts. */
export const TONE_STEP_MS = 2000;
const SIDES = ['left', 'right'] as const;
const CHANNELS = [...SIDES, 'both'] as const;
type Channel = (typeof CHANNELS)[number];

/** The step of the cycle at server time `now`: every screen shows the
    same step at the same moment. */
export const toneChannel = (now: number): Channel =>
  CHANNELS[Math.floor(now / TONE_STEP_MS) % CHANNELS.length]!;

/** The meter's scale, -60 to 0 dBFS, in steps of 1.5 dB. */
const SEGMENTS = 40;
const FLOOR_DB = -60;
const STEP_DB = -FLOOR_DB / SEGMENTS;
const LIT = Math.round((TONE_DBFS - FLOOR_DB) / STEP_DB);
/** Where the segments start (past the channel name and its gap), and the
    gap between two, in slate pixels: as `screen.css` lays the meter out. */
const METER_START = 80;
const CELL_GAP = 8;

/**
 * The audio check: the tone's figures, a meter per channel lit only while
 * that channel plays, and which channel plays now. Where `audible`, the
 * tone plays in step with the meter, and stops when the block leaves.
 */
function Tone({ now, audible }: { now: number; audible: boolean }) {
  const { t } = useTranslation();
  const channel = toneChannel(now);
  useTone(audible ? channel : null);
  const playing = (side: 'left' | 'right') =>
    channel === side || channel === 'both';
  return (
    <div className="bc-pattern-tone" data-pattern="tone" data-channel={channel}>
      <div className="figures">
        <b>{t('studio.slate.pattern.toneHz', { khz: TONE_HZ / 1000 })}</b>
        <span>
          {t('studio.slate.pattern.toneLevel', {
            level: `−${-TONE_DBFS}`,
          })}
        </span>
      </div>
      <div className="meters">
        {SIDES.map((side) => (
          <div key={side} className="meter" data-on={playing(side)}>
            <span className="side">
              {t(`studio.slate.pattern.short.${side}`)}
            </span>
            <span className="cells">
              {Array.from({ length: SEGMENTS }, (_, k) => (
                <i
                  key={k}
                  data-zone={
                    k < LIT ? 'ok' : k < SEGMENTS - 4 ? 'high' : 'over'
                  }
                  data-lit={playing(side) && k < LIT}
                />
              ))}
            </span>
          </div>
        ))}
        <span
          className="mark"
          style={{
            left: `calc(${METER_START}px + (100% - ${METER_START + (SEGMENTS - 1) * CELL_GAP}px) * ${LIT / SEGMENTS} + ${LIT * CELL_GAP - CELL_GAP / 2}px)`,
          }}
        >
          {t('studio.slate.pattern.mark', { level: `−${-TONE_DBFS}` })}
        </span>
      </div>
      <div className="now">{t(`studio.slate.pattern.channel.${channel}`)}</div>
      <p className="note">
        {audible
          ? t('studio.slate.pattern.obsLevel')
          : t('studio.slate.pattern.silent')}
      </p>
    </div>
  );
}

/**
 * Plays the tone on `channel` (none while null): one oscillator into a
 * gain per side, so both sides carry the full level at once rather than
 * a pan's -3 dB. The sound stops when the component unmounts.
 */
function useTone(channel: Channel | null) {
  const nodes = useRef<{
    context: AudioContext;
    left: GainNode;
    right: GainNode;
  } | null>(null);
  const on = channel !== null;
  useEffect(() => {
    if (!on || typeof AudioContext === 'undefined') return;
    const context = new AudioContext();
    const tone = new OscillatorNode(context, {
      type: 'sine',
      frequency: TONE_HZ,
    });
    const left = new GainNode(context, { gain: 0 });
    const right = new GainNode(context, { gain: 0 });
    const merger = new ChannelMergerNode(context, { numberOfInputs: 2 });
    tone.connect(left).connect(merger, 0, 0);
    tone.connect(right).connect(merger, 0, 1);
    merger.connect(context.destination);
    tone.start();
    void context.resume();
    nodes.current = { context, left, right };
    return () => {
      nodes.current = null;
      tone.stop();
      void context.close();
    };
  }, [on]);
  useEffect(() => {
    const current = nodes.current;
    if (!current || channel === null) return;
    const level = 10 ** (TONE_DBFS / 20);
    const at = current.context.currentTime;
    // A few milliseconds' ramp, so a step never clicks.
    current.left.gain.setTargetAtTime(
      channel === 'right' ? 0 : level,
      at,
      0.005,
    );
    current.right.gain.setTargetAtTime(
      channel === 'left' ? 0 : level,
      at,
      0.005,
    );
  }, [channel, on]);
}

/** The fine stripes' squares: where they sit on the frame, and their side. */
const STRIPES = 160;
const STRIPE_AT: [number, number][] = [
  [120, 120],
  [CANVAS.w - 120 - STRIPES, 120],
  [(CANVAS.w - STRIPES) / 2, (CANVAS.h - STRIPES) / 2],
  [120, CANVAS.h - 120 - STRIPES],
  [CANVAS.w - 120 - STRIPES, CANVAS.h - 120 - STRIPES],
];

/**
 * The alignment grid, on the frame whatever the block's place: a line
 * every 60 px, every fourth named by its place, a one pixel line on each
 * edge of the frame, and squares of one pixel stripes that stay sharp
 * black and white only when the picture reaches the output at 1:1.
 */
function PixelGrid({ x, y }: { x: number; y: number }) {
  const { t } = useTranslation();
  const { w, h } = CANVAS;
  const lines = [];
  for (let gx = 60; gx < w; gx += 60) {
    lines.push(
      <line
        key={`x${gx}`}
        data-major={gx % 240 === 0}
        x1={gx + 0.5}
        x2={gx + 0.5}
        y1={0}
        y2={h}
      />,
    );
  }
  for (let gy = 60; gy < h; gy += 60) {
    lines.push(
      <line
        key={`y${gy}`}
        data-major={gy % 240 === 0}
        x1={0}
        x2={w}
        y1={gy + 0.5}
        y2={gy + 0.5}
      />,
    );
  }
  const marks = [];
  for (let gx = 240; gx < w; gx += 240) {
    marks.push(
      <text key={`mx${gx}`} x={gx + 8} y={36}>
        {gx}
      </text>,
    );
  }
  for (let gy = 240; gy < h; gy += 240) {
    marks.push(
      <text key={`my${gy}`} x={12} y={gy - 10}>
        {gy}
      </text>,
    );
  }
  return (
    <svg
      className="bc-pattern-grid"
      data-pattern="grid"
      width={w}
      height={h}
      viewBox={`0 0 ${w} ${h}`}
      style={{ left: -x, top: -y }}
      shapeRendering="crispEdges"
      aria-hidden
    >
      <defs>
        <pattern
          id="bc-stripes-v"
          width={2}
          height={1}
          patternUnits="userSpaceOnUse"
        >
          <rect width={1} height={1} fill="#ffffff" />
          <rect x={1} width={1} height={1} fill="#000000" />
        </pattern>
        <pattern
          id="bc-stripes-h"
          width={1}
          height={2}
          patternUnits="userSpaceOnUse"
        >
          <rect width={1} height={1} fill="#ffffff" />
          <rect y={1} width={1} height={1} fill="#000000" />
        </pattern>
      </defs>
      <rect width={w} height={h} fill="#131313" />
      <g className="lines">{lines}</g>
      <rect
        className="edge"
        x={0.5}
        y={0.5}
        width={w - 1}
        height={h - 1}
        fill="none"
      />
      {STRIPE_AT.map(([sx, sy]) => (
        <g key={`${sx},${sy}`} className="stripes">
          <rect
            x={sx}
            y={sy}
            width={STRIPES / 2}
            height={STRIPES}
            fill="url(#bc-stripes-v)"
          />
          <rect
            x={sx + STRIPES / 2}
            y={sy}
            width={STRIPES / 2}
            height={STRIPES}
            fill="url(#bc-stripes-h)"
          />
        </g>
      ))}
      <g className="marks">{marks}</g>
      <text className="note" x={w / 2} y={h - 48} textAnchor="middle">
        {t('studio.slate.pattern.pixels')}
      </text>
    </svg>
  );
}

/**
 * Each frame the page draws: its server time, its count, and the frames
 * drawn in the second before it, read from the browser's frame clock.
 */
function useFrames(): { now: number; frame: number; fps: number } {
  const [state, setState] = useState(() => ({
    now: serverNow(),
    frame: 0,
    fps: 0,
  }));
  useEffect(() => {
    const drawn: number[] = [];
    let frame = 0;
    let id = 0;
    const tick = (at: number) => {
      frame += 1;
      drawn.push(at);
      while (drawn.length > 0 && drawn[0]! <= at - 1000) drawn.shift();
      setState({ now: serverNow(), frame, fps: drawn.length });
      id = requestAnimationFrame(tick);
    };
    id = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(id);
  }, []);
  return state;
}

/** Tenths of a second, as the clock sync lights them. */
const TENTHS = 10;

/**
 * The clock sync: the server's time to the millisecond, a row of ten cells
 * lighting the tenth of the second, and a beat that lights for the first
 * tenth of each second. Every screen reads the server's clock, so two
 * outputs side by side light the same cell; a capture behind the program
 * shows by how many.
 */
function Sync() {
  const { t } = useTranslation();
  const { now } = useFrames();
  const ms = ((now % 1000) + 1000) % 1000;
  const tenth = Math.floor(ms / 100);
  const time = `${new Intl.DateTimeFormat('en-GB', {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hourCycle: 'h23',
  }).format(now)}.${String(Math.floor(ms)).padStart(3, '0')}`;
  return (
    <div className="bc-pattern-sync" data-pattern="sync" data-tenth={tenth}>
      <div className="time">
        <b>{time}</b>
        <i className="beat" data-on={tenth === 0} />
      </div>
      <div className="cells">
        {Array.from({ length: TENTHS }, (_, k) => (
          <i key={k} data-lit={k === tenth}>
            {`.${k}`}
          </i>
        ))}
      </div>
      <p className="note">{t('studio.slate.pattern.sync')}</p>
    </div>
  );
}

/** Frames a second the motion check expects, and so the strip's cells. */
const FRAME_CELLS = 60;

/**
 * The motion check: a bar crossing the block at an even speed, a strip
 * that lights one cell a frame, and the frames a second this page draws.
 * A recording that drops a frame skips a cell; one that stutters shows
 * the bar jump.
 */
function Motion() {
  const { t } = useTranslation();
  const { now, frame, fps } = useFrames();
  const across = (((now % 2000) + 2000) % 2000) / 2000;
  return (
    <div className="bc-pattern-motion" data-pattern="motion" data-fps={fps}>
      <div className="figures">
        <b>{t('studio.slate.pattern.fps', { fps })}</b>
        <span>{t('studio.slate.pattern.fpsNote')}</span>
      </div>
      <div className="track">
        <i style={{ left: `calc((100% - 48px) * ${across.toFixed(4)})` }} />
      </div>
      <div className="cells">
        {Array.from({ length: FRAME_CELLS }, (_, k) => (
          <i key={k} data-lit={k === frame % FRAME_CELLS} />
        ))}
      </div>
    </div>
  );
}
