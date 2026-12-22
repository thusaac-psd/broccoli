import type {
  SlateSummary,
  StoredSlate as ServedSlate,
} from '../contract.gen.ts';
import type { FloorProps } from './floor.ts';

// A slate as the server stores it (`slate.rs`): a 1920×1080 frame of blocks
// that the overlays draw as the `slate` scene. The server checks every
// slate before it stores one; a screen still reads each field it draws with
// a guard, so a newer console's slate never breaks an older overlay.

/** The canvas every slate is laid out on. */
export const CANVAS = { w: 1920, h: 1080 } as const;

export type Role = 'display' | 'title' | 'kicker' | 'body' | 'small';
export type Align = 'start' | 'center' | 'end';
export type Weight = 'regular' | 'bold';
export type Colour =
  | 'paper'
  | 'muted'
  | 'accent'
  | 'secondary'
  | 'white'
  | 'black';
export type Fit = 'cover' | 'contain';

/** How a block sets its text: a role the theme draws, never a free font. */
export type TypeSet = {
  role: Role;
  align: Align;
  weight: Weight;
  colour: Colour;
  /** Up to two steps smaller (-2) or larger (2) than the role. */
  step?: -2 | -1 | 0 | 1 | 2;
};

/** How a sponsors block lays the logos out: all in a row, a grid, or one at a time. */
export const SPONSOR_LAYOUTS = ['strip', 'grid', 'rotate'] as const;
export type SponsorLayout = (typeof SPONSOR_LAYOUTS)[number];
/** How long a rotating sponsors block shows each logo, in seconds. */
export const SPONSOR_SECONDS = { min: 2, max: 60, start: 8 } as const;

/** What a clock block counts. */
export const CLOCK_MODES = ['to_start', 'to_end', 'contest', 'local'] as const;
export type ClockMode = (typeof CLOCK_MODES)[number];

/** The moments a text block can leave the slate at. */
export const UNTILS = ['start', 'end'] as const;
export type Until = (typeof UNTILS)[number];

/** How a clock block draws its time: one line of digits, hours, minutes
    and seconds apart with their names beneath, or digits in a ring that
    empties as the time runs out. */
export const CLOCK_STYLES = ['digits', 'units', 'ring'] as const;
export type ClockStyle = (typeof CLOCK_STYLES)[number];
export const RING_MINUTES = { min: 1, max: 240, start: 15 } as const;

/** How long a tile scoreboard shows each page, in seconds. */
export const TILE_SECONDS = { min: 2, max: 60, start: 8 } as const;

/** The test patterns: colour bars, the safe areas, the audio check, the
    alignment grid, the clock sync and the motion check. */
export const PATTERNS = [
  'bars',
  'safe',
  'tone',
  'grid',
  'sync',
  'motion',
] as const;
export type Pattern = (typeof PATTERNS)[number];

/** The charts: solves over contest time, each problem's teams, and the
    leading teams' solves over contest time. */
export const CHARTS = ['solves', 'problems', 'leaders'] as const;
export type ChartKind = (typeof CHARTS)[number];

export type BlockContent =
  | {
      kind: 'text';
      props: TypeSet & {
        text: string;
        /** The block leaves the slate once the contest starts or ends. */
        until?: Until;
      };
    }
  | {
      kind: 'image';
      props: { asset: string; fit: Fit; opacity?: number };
    }
  | {
      kind: 'clock';
      props: TypeSet & {
        mode: ClockMode;
        style?: ClockStyle;
        /** The minutes a ring counting down to the start empties over. */
        span?: number;
        /** What the block says once the moment it counts to has passed;
            absent, its own words for it. */
        after?: string;
      };
    }
  | { kind: 'title'; props: TypeSet }
  | {
      kind: 'stats';
      props: TypeSet & { items: ('teams' | 'problems' | 'length')[] };
    }
  | {
      kind: 'sponsors';
      props: {
        layout: SponsorLayout;
        /** How long a rotating block shows each logo; 8 when unset. */
        seconds?: number;
      };
    }
  | { kind: 'qr'; props: { url: string } }
  | { kind: 'live'; props: { feed: 'bar' | 'ticker' | 'top' } }
  | { kind: 'pattern'; props: { pattern: Pattern } }
  | { kind: 'chart'; props: { chart: ChartKind } }
  | { kind: 'floor'; props: FloorProps }
  | {
      kind: 'tiles';
      props: {
        /** How long each page shows; 8 when unset. */
        seconds?: number;
        /** The first page shows this many page times, so the top of the
            board is on screen longest; 2 when unset. */
        top_hold?: 1 | 2;
      };
    };

export type Block = BlockContent & {
  id: string;
  x: number;
  y: number;
  w: number;
  h: number;
  locked?: boolean;
  hidden?: boolean;
};

export interface Slate {
  theme: string;
  background: {
    source: 'theme' | 'kit' | 'asset';
    asset?: string;
    fit: Fit;
  };
  blocks: Block[];
}

/** One slate at one version, as the server answers it. */
export type StoredSlate = Omit<ServedSlate, 'slate'> & { slate: Slate };

/** `served` with its blocks read by their kind: the server checks each
    block's props against its kind before it stores a slate. */
export const storedSlate = (served: ServedSlate): StoredSlate => ({
  ...served,
  slate: served.slate as Slate,
});

export type { SlateSummary };

const KINDS = new Set([
  'text',
  'image',
  'clock',
  'title',
  'stats',
  'sponsors',
  'qr',
  'live',
  'pattern',
  'chart',
  'floor',
  'tiles',
]);

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

const isWhole = (value: unknown): value is number =>
  typeof value === 'number' && Number.isInteger(value);

/**
 * The blocks of `value` this screen can draw, in order: a block of a kind
 * it does not know, or with no place on the canvas, is left out, so the
 * rest still draws. Null when `value` is not a slate at all.
 */
export function readSlate(value: unknown): Slate | null {
  if (!isObject(value) || !isObject(value.background)) return null;
  if (!Array.isArray(value.blocks)) return null;
  const bg = value.background;
  const source =
    bg.source === 'kit' || bg.source === 'asset' ? bg.source : 'theme';
  const blocks: Block[] = [];
  for (const raw of value.blocks) {
    if (!isObject(raw) || typeof raw.kind !== 'string') continue;
    if (!KINDS.has(raw.kind) || !isObject(raw.props)) continue;
    if (![raw.x, raw.y, raw.w, raw.h].every(isWhole)) continue;
    blocks.push(raw as unknown as Block);
  }
  return {
    theme: typeof value.theme === 'string' ? value.theme : 'default',
    background: {
      source,
      asset: typeof bg.asset === 'string' ? bg.asset : undefined,
      fit: bg.fit === 'contain' ? 'contain' : 'cover',
    },
    blocks,
  };
}

/** A content hash as the host names broadcast pictures. */
export const isHash = (text: string): boolean => /^[0-9a-f]{64}$/.test(text);

/** The broadcast pictures `slate` draws, by hash, each once. */
export function slatePictures(slate: Slate): string[] {
  const out = new Set<string>();
  if (slate.background.source === 'asset' && slate.background.asset) {
    out.add(slate.background.asset);
  }
  for (const block of slate.blocks) {
    if (block.kind === 'image' && isHash(block.props.asset)) {
      out.add(block.props.asset);
    }
  }
  return [...out].filter(isHash);
}
