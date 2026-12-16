// The brand kit slates bind to: read leniently, so a screen draws what it
// can, and its colours checked for contrast before any text uses them.

/** One sponsor's logo, with its average luminance (0 black, 1 white), and
    whether it fills its picture edge to edge, as one on a white background
    does. */
export interface Sponsor {
  asset: string;
  luma: number;
  opaque?: boolean;
}

export type Tone = 'dark' | 'light';

export interface Kit {
  logo?: string;
  /** Whether the logo fills its picture edge to edge. */
  logo_opaque?: boolean;
  wordmark?: string;
  background?: string;
  sponsors: Sponsor[];
  accent?: string;
  secondary?: string;
  tone: Tone;
}

/** The kit as stored, with the version a save names. */
export interface StoredKit {
  version: number;
  kit: Kit;
}

/** The most sponsor logos a kit holds. */
export const SPONSORS_MAX = 24;
/** The contrast text needs against what it sits on (WCAG AA). */
export const TEXT_CONTRAST = 4.5;

export const EMPTY_KIT: Kit = { sponsors: [], tone: 'dark' };

/** The kit slots a picture binding may name. */
export type KitSlot = 'logo' | 'wordmark' | 'background';
export const KIT_SLOTS: readonly KitSlot[] = ['logo', 'wordmark', 'background'];

const HASH = /^[0-9a-f]{64}$/;
const COLOUR = /^#[0-9a-f]{6}$/;

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

const hash = (value: unknown): string | undefined =>
  typeof value === 'string' && HASH.test(value) ? value : undefined;

const colour = (value: unknown): string | undefined =>
  typeof value === 'string' && COLOUR.test(value) ? value : undefined;

/** `value` as a kit: what does not read is left empty. */
export function readKit(value: unknown): Kit {
  if (!isObject(value)) return EMPTY_KIT;
  const sponsors: Sponsor[] = [];
  if (Array.isArray(value.sponsors)) {
    for (const raw of value.sponsors) {
      if (!isObject(raw)) continue;
      const asset = hash(raw.asset);
      const luma = typeof raw.luma === 'number' ? raw.luma : 0.5;
      if (asset) {
        sponsors.push({
          asset,
          luma: Math.min(1, Math.max(0, luma)),
          ...(raw.opaque === true ? { opaque: true } : {}),
        });
      }
    }
  }
  return {
    logo: hash(value.logo),
    ...(value.logo_opaque === true ? { logo_opaque: true } : {}),
    wordmark: hash(value.wordmark),
    background: hash(value.background),
    sponsors: sponsors.slice(0, SPONSORS_MAX),
    accent: colour(value.accent),
    secondary: colour(value.secondary),
    tone: value.tone === 'light' ? 'light' : 'dark',
  };
}

/** The pictures the kit names, by hash, each once. */
export function kitPictures(kit: Kit): string[] {
  const out = new Set<string>();
  for (const slot of KIT_SLOTS) {
    const picture = kit[slot];
    if (picture) out.add(picture);
  }
  for (const sponsor of kit.sponsors) out.add(sponsor.asset);
  return [...out];
}

/** `kit:logo` and the like: the slot a picture binding names, if it does. */
export function kitSlot(picture: string): KitSlot | null {
  const slot = picture.startsWith('kit:') ? picture.slice(4) : '';
  return (KIT_SLOTS as readonly string[]).includes(slot)
    ? (slot as KitSlot)
    : null;
}

/** Relative luminance of `#rrggbb` (WCAG 2). */
export function luminance(hex: string): number {
  const channel = (i: number) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5);
}

/** The contrast ratio of two `#rrggbb` colours, 1 to 21. */
export function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi! + 0.05) / (lo! + 0.05);
}

/** The frame and text colours a tone draws slates in (`screen.css`). The
    ground is the point of the theme's ground text is hardest to read on:
    the brightest glow on the dark tone, the deepest on the light. */
export const TONE: Record<Tone, { ground: string; paper: string }> = {
  dark: { ground: '#55299f', paper: '#f4f1fb' },
  light: { ground: '#d5c8fd', paper: '#1b1530' },
};

/**
 * The kit's `role` colour if text in it reads on the tone's frame, else
 * null: the renderer then sets that text in `paper`, and the kit panel
 * warns.
 */
export function readableColour(
  kit: Kit,
  role: 'accent' | 'secondary',
): string | null {
  const value = kit[role];
  if (!value) return null;
  return contrast(value, TONE[kit.tone].ground) >= TEXT_CONTRAST ? value : null;
}

/**
 * Whether a sponsor's logo needs a plate behind it to show on the tone's
 * frame: a dark logo on a dark frame, or a light one on a light frame.
 */
export function needsPlate(sponsor: Sponsor, tone: Tone): boolean {
  return tone === 'dark' ? sponsor.luma < 0.35 : sponsor.luma > 0.75;
}

/**
 * What a sponsor's logo sits on: a rounded white card when it fills its
 * picture edge to edge, so its own background reads as the card's rather
 * than as a hard rectangle; the tone's plate when it would vanish on the
 * frame; else nothing.
 */
export function plateOf(
  sponsor: Sponsor,
  tone: Tone,
): 'card' | Tone | undefined {
  if (sponsor.opaque) return 'card';
  return needsPlate(sponsor, tone) ? tone : undefined;
}
