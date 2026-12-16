// How a logo's picture looks: read from its pixels, once it has loaded, by
// whatever draws or picks it. Nothing about it is stored, so a picture reads
// the same way in every kit, old or new.

/** The side, in pixels, a logo is sampled at. */
export const SAMPLE = 32;

/** The share of a picture's edge that must be solid for it to read as
    filling the picture. */
const SOLID_EDGE = 0.9;

export interface LogoLook {
  /** The average luminance over its opaque pixels, 0 (black) to 1 (white). */
  luma: number;
  /** The colour it fills its edge with, `#rrggbb`, when it fills the picture
      edge to edge, as a logo on a white or coloured ground does; else null,
      for a logo cut out of its picture. */
  ground: string | null;
}

/** What a picture with nothing to read looks like: mid-grey, cut out. */
export const UNKNOWN_LOOK: LogoLook = { luma: 0.5, ground: null };

const hex = (value: number) => Math.round(value).toString(16).padStart(2, '0');

/** The look of a `side`×`side` RGBA sample of a picture. */
export function lookOf(data: ArrayLike<number>, side: number): LogoLook {
  let sum = 0;
  let weight = 0;
  let edge = 0;
  const solid = [0, 0, 0, 0];
  for (let i = 0; i < data.length; i += 4) {
    const alpha = data[i + 3]! / 255;
    const x = (i / 4) % side;
    const y = Math.floor(i / 4 / side);
    if (x === 0 || y === 0 || x === side - 1 || y === side - 1) {
      edge += 1;
      if (alpha > 0.95) {
        solid[0]! += data[i]!;
        solid[1]! += data[i + 1]!;
        solid[2]! += data[i + 2]!;
        solid[3]! += 1;
      }
    }
    if (alpha === 0) continue;
    const luma =
      (0.2126 * data[i]! + 0.7152 * data[i + 1]! + 0.0722 * data[i + 2]!) / 255;
    sum += luma * alpha;
    weight += alpha;
  }
  const count = solid[3]!;
  return {
    luma: weight === 0 ? 0.5 : Math.round((sum / weight) * 1000) / 1000,
    ground:
      edge > 0 && count >= edge * SOLID_EDGE
        ? `#${hex(solid[0]! / count)}${hex(solid[1]! / count)}${hex(solid[2]! / count)}`
        : null,
  };
}

/** The look of a loaded picture, or the unknown look where it can't be
    read. */
export function lookOfImage(image: HTMLImageElement): LogoLook {
  const canvas = document.createElement('canvas');
  canvas.width = SAMPLE;
  canvas.height = SAMPLE;
  const context = canvas.getContext('2d', { willReadFrequently: true });
  if (!context) return UNKNOWN_LOOK;
  try {
    context.drawImage(image, 0, 0, SAMPLE, SAMPLE);
    return lookOf(context.getImageData(0, 0, SAMPLE, SAMPLE).data, SAMPLE);
  } catch {
    return UNKNOWN_LOOK;
  }
}

/** The look of the picture at `url`, read once it loads. */
export async function measureLogo(url: string): Promise<LogoLook> {
  const image = new Image();
  image.src = url;
  try {
    await image.decode();
  } catch {
    return UNKNOWN_LOOK;
  }
  return lookOfImage(image);
}
