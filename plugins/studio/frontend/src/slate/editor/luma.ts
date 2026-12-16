/** The side, in pixels, a logo is sampled at. */
const SAMPLE = 32;

/** What a logo's picture shows of it. */
export interface LogoLook {
  /** The average luminance over its opaque pixels, 0 (black) to 1 (white). */
  luma: number;
  /** Whether it fills the picture edge to edge, as a logo on a white
      background does. */
  opaque: boolean;
}

/** The share of a picture's edge that must be solid for it to read as
    filling the picture. */
const SOLID_EDGE = 0.9;

/**
 * How the picture at `url` looks: what decides whether a sponsor's logo
 * needs a plate to show on the frame, or a card to round off its own
 * background. A picture with nothing opaque, or one that does not load,
 * reads as mid-grey with a clear edge.
 */
export async function measureLogo(url: string): Promise<LogoLook> {
  const unknown = { luma: 0.5, opaque: false };
  const image = new Image();
  image.src = url;
  try {
    await image.decode();
  } catch {
    return unknown;
  }
  const canvas = document.createElement('canvas');
  canvas.width = SAMPLE;
  canvas.height = SAMPLE;
  const context = canvas.getContext('2d', { willReadFrequently: true });
  if (!context) return unknown;
  context.drawImage(image, 0, 0, SAMPLE, SAMPLE);
  const { data } = context.getImageData(0, 0, SAMPLE, SAMPLE);
  let sum = 0;
  let weight = 0;
  let edge = 0;
  let solid = 0;
  for (let i = 0; i < data.length; i += 4) {
    const alpha = data[i + 3]! / 255;
    const x = (i / 4) % SAMPLE;
    const y = Math.floor(i / 4 / SAMPLE);
    if (x === 0 || y === 0 || x === SAMPLE - 1 || y === SAMPLE - 1) {
      edge += 1;
      if (alpha > 0.95) solid += 1;
    }
    if (alpha === 0) continue;
    const luma =
      (0.2126 * data[i]! + 0.7152 * data[i + 1]! + 0.0722 * data[i + 2]!) / 255;
    sum += luma * alpha;
    weight += alpha;
  }
  return {
    luma: weight === 0 ? 0.5 : Math.round((sum / weight) * 1000) / 1000,
    opaque: solid >= edge * SOLID_EDGE,
  };
}
