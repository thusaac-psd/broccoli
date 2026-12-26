/**
 * The balloon colors organizers pick from: the colors balloons are sold in,
 * each with the pack key of its name, so a runner reads the name in their
 * own language whatever language the organizer set it in.
 */
export const PALETTE = [
  { hex: '#e53935', key: 'balloons.color.red' },
  { hex: '#fb8c00', key: 'balloons.color.orange' },
  { hex: '#fdd835', key: 'balloons.color.yellow' },
  { hex: '#43a047', key: 'balloons.color.green' },
  { hex: '#9ccc65', key: 'balloons.color.lightGreen' },
  { hex: '#1e88e5', key: 'balloons.color.blue' },
  { hex: '#4fc3f7', key: 'balloons.color.lightBlue' },
  { hex: '#3949ab', key: 'balloons.color.navy' },
  { hex: '#8e24aa', key: 'balloons.color.purple' },
  { hex: '#ec407a', key: 'balloons.color.pink' },
  { hex: '#6d4c41', key: 'balloons.color.brown' },
  { hex: '#c9a227', key: 'balloons.color.gold' },
  { hex: '#bdbdbd', key: 'balloons.color.silver' },
  { hex: '#ffffff', key: 'balloons.color.white' },
  { hex: '#212121', key: 'balloons.color.black' },
] as const;

export type PaletteKey = (typeof PALETTE)[number]['key'];

/** The pack key naming `hex`, when it is a palette color. */
export function paletteKey(hex: string | null): PaletteKey | null {
  if (!hex) return null;
  const lower = hex.toLowerCase();
  return PALETTE.find((c) => c.hex === lower)?.key ?? null;
}

/** The relative luminance of `#rrggbb`, 0 for black to 1 for white (WCAG). */
function luminance(hex: string): number {
  const channel = (at: number) => {
    const c = Number.parseInt(hex.slice(at, at + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5);
}

/** The contrast ratio of two `#rrggbb` colors, from 1 to 21 (WCAG). */
export function contrast(a: string, b: string): number {
  const [x, y] = [luminance(a), luminance(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

/**
 * The text color that reads better on `hex`. Pure black and white: one of
 * the two has a contrast of at least 4.5 on every color, custom ones too.
 */
export function inkOn(hex: string): '#000000' | '#ffffff' {
  return contrast(hex, '#000000') >= contrast(hex, '#ffffff')
    ? '#000000'
    : '#ffffff';
}
