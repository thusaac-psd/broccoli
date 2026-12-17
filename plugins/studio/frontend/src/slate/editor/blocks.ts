// What a block the editor adds starts as: a size and props that already
// look finished, centred in the safe area.

import type { Block, BlockContent } from '../model.ts';

export type Kind = Block['kind'];

/** The kinds the editor adds, in the order its menu lists them. */
export const KINDS: readonly Kind[] = [
  'text',
  'title',
  'image',
  'clock',
  'stats',
  'qr',
  'live',
  'tiles',
  'sponsors',
  'chart',
  'floor',
  'pattern',
];

const TYPE = {
  align: 'center',
  weight: 'bold',
  colour: 'paper',
} as const;

/** What a new block says until it is edited. */
export interface Starts {
  /** A text block's words. */
  text: string;
  /** Where a QR code points: the contest's own page. */
  url: string;
}

/** A new block of `kind`, with no id yet. */
export function newBlock(kind: Kind, starts: Starts): Omit<Block, 'id'> {
  const content = contentOf(kind, starts);
  const [w, h] = SIZE[kind];
  return {
    ...content,
    x: Math.round((1920 - w) / 2 / 8) * 8,
    y: Math.round((1080 - h) / 2 / 8) * 8,
    w,
    h,
  } as Omit<Block, 'id'>;
}

const SIZE: Record<Kind, [number, number]> = {
  text: [960, 160],
  title: [1440, 200],
  image: [480, 480],
  clock: [480, 160],
  stats: [960, 160],
  qr: [240, 240],
  live: [960, 320],
  sponsors: [1728, 160],
  pattern: [1920, 1080],
  chart: [1200, 640],
  floor: [1728, 760],
  tiles: [1728, 976],
};

function contentOf(kind: Kind, { text, url }: Starts): BlockContent {
  switch (kind) {
    case 'text':
      return { kind, props: { ...TYPE, role: 'title', text } };
    case 'title':
      return { kind, props: { ...TYPE, role: 'display' } };
    case 'image':
      return { kind, props: { asset: 'kit:logo', fit: 'contain' } };
    case 'clock':
      return { kind, props: { ...TYPE, role: 'display', mode: 'to_start' } };
    case 'stats':
      return {
        kind,
        props: {
          ...TYPE,
          role: 'title',
          items: ['teams', 'problems', 'length'],
        },
      };
    case 'qr':
      return { kind, props: { url } };
    case 'live':
      return { kind, props: { feed: 'top' } };
    case 'sponsors':
      return { kind, props: { layout: 'strip' } };
    case 'pattern':
      return { kind, props: { pattern: 'bars' } };
    case 'chart':
      return { kind, props: { chart: 'solves' } };
    case 'floor':
      return {
        kind,
        props: { room: '', rows: 0, cols: 0, aisles: [], grid: '' },
      };
    case 'tiles':
      return { kind, props: {} };
    default:
      return kind satisfies never;
  }
}
