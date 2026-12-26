import { useTranslation } from '@broccoli/web-sdk/i18n';
import type { CSSProperties } from 'react';

import type { Part } from './countdown.ts';
import { FLOOR } from './fit.ts';

/** About how wide a figure sets, in ems, with the slate's even figures. */
const FIGURE_EMS = 0.6;

/**
 * Hours, minutes and seconds apart, each named beneath, as large as the
 * block allows; the names never below the floor.
 */
export function Units({
  parts,
  w,
  h,
  colour,
  justify,
}: {
  parts: Part[];
  w: number;
  h: number;
  colour: string;
  justify: CSSProperties['justifyContent'];
}) {
  const { t } = useTranslation();
  // Each group two figures wide, with half a figure size between groups.
  const across = parts.length * 2 * FIGURE_EMS + (parts.length - 1) * 0.5;
  const fromWidth = w / across;
  const label = Math.max(FLOOR, Math.round(Math.min(fromWidth, h) * 0.16));
  const size = Math.max(FLOOR, Math.floor(Math.min(fromWidth, h - label - 8)));
  return (
    <div
      className="bc-slate-units"
      style={{ justifyContent: justify, gap: size * 0.5 }}
    >
      {/* Every group as wide as two figures, so an hour of one figure
          leaves the same gaps as the rest. */}
      {parts.map((part) => (
        <div
          key={part.unit}
          data-unit={part.unit}
          style={{ width: Math.ceil(size * 2 * FIGURE_EMS) }}
        >
          <b style={{ fontSize: size, color: colour }}>{part.value}</b>
          <span style={{ fontSize: label }}>
            {t(`studio.slate.units.${part.unit}`)}
          </span>
        </div>
      ))}
    </div>
  );
}

/**
 * The digits inside a ring drawn for `share` of its round, clockwise from the
 * top: it empties as a countdown runs out, and fills as time run adds up.
 */
export function Ring({
  text,
  share,
  w,
  h,
  colour,
  justify,
}: {
  text: string;
  share: number;
  w: number;
  h: number;
  colour: string;
  justify: CSSProperties['justifyContent'];
}) {
  const side = Math.min(w, h);
  const stroke = Math.max(8, Math.round(side * 0.06));
  const r = (side - stroke) / 2;
  const round = 2 * Math.PI * r;
  // The digits take most of the ring's inside width; a colon sets
  // narrower than a figure, so the text is a little under this.
  const size = Math.max(
    FLOOR,
    Math.floor(((side - 2 * stroke) * 0.8) / (text.length * 0.45)),
  );
  return (
    <div className="bc-slate-ring" style={{ justifyContent: justify }}>
      <svg
        width={side}
        height={side}
        viewBox={`0 0 ${side} ${side}`}
        data-share={share.toFixed(3)}
      >
        <circle
          className="track"
          cx={side / 2}
          cy={side / 2}
          r={r}
          strokeWidth={stroke}
        />
        {share > 0 ? (
          <circle
            className="left"
            cx={side / 2}
            cy={side / 2}
            r={r}
            strokeWidth={stroke}
            strokeDasharray={`${round * share} ${round}`}
            transform={`rotate(-90 ${side / 2} ${side / 2})`}
          />
        ) : null}
        <text
          x={side / 2}
          y={side / 2}
          textAnchor="middle"
          dominantBaseline="central"
          style={{ fontSize: size, fill: colour }}
        >
          {text}
        </text>
      </svg>
    </div>
  );
}
