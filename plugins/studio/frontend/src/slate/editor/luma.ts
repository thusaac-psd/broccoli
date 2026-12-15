/** The side, in pixels, a logo is sampled at. */
const SAMPLE = 32;

/**
 * The average luminance of the picture at `url`, 0 (black) to 1 (white),
 * over its opaque pixels: what decides whether a sponsor's logo needs a
 * plate to show on the frame. A picture with nothing opaque, or one that
 * does not load, reads as mid-grey.
 */
export async function measureLuma(url: string): Promise<number> {
  const image = new Image();
  image.src = url;
  try {
    await image.decode();
  } catch {
    return 0.5;
  }
  const canvas = document.createElement('canvas');
  canvas.width = SAMPLE;
  canvas.height = SAMPLE;
  const context = canvas.getContext('2d', { willReadFrequently: true });
  if (!context) return 0.5;
  context.drawImage(image, 0, 0, SAMPLE, SAMPLE);
  const { data } = context.getImageData(0, 0, SAMPLE, SAMPLE);
  let sum = 0;
  let weight = 0;
  for (let i = 0; i < data.length; i += 4) {
    const alpha = data[i + 3]! / 255;
    if (alpha === 0) continue;
    const luma =
      (0.2126 * data[i]! + 0.7152 * data[i + 1]! + 0.0722 * data[i + 2]!) / 255;
    sum += luma * alpha;
    weight += alpha;
  }
  return weight === 0 ? 0.5 : Math.round((sum / weight) * 1000) / 1000;
}
