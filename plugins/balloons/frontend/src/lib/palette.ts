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

/** Whether `hex` is light enough that it needs an outline and dark text. */
export function isLight(hex: string): boolean {
  const n = Number.parseInt(hex.slice(1), 16);
  if (Number.isNaN(n) || hex.length !== 7) return false;
  const r = (n >> 16) & 0xff;
  const g = (n >> 8) & 0xff;
  const b = n & 0xff;
  // Relative luminance, by the sRGB weights.
  return (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255 > 0.6;
}
