/**
 * A picture file made ready for the server's limits on team pictures: a
 * PNG, JPEG or WebP of at most 1 MiB and 4096 pixels a side. A file that
 * already fits goes up as it is; any other image the browser can draw (an
 * SVG logo, a camera's 6000-pixel photo, a GIF) is drawn again at the size
 * a broadcast shows it.
 */

import type { PictureKind } from './team-pictures.ts';

/** The server's limits (`TEAM_IMAGE_MAX_BYTES`, `TEAM_IMAGE_MAX_SIDE`). */
export const PICTURE_MAX_BYTES = 1024 * 1024;
const PICTURE_MAX_SIDE = 4096;

/** The longest side a picture is drawn at: what an overlay shows, doubled. */
const DRAWN_SIDE: Record<PictureKind, number> = { logo: 512, photo: 1600 };

const KEPT_TYPES = new Set(['image/png', 'image/jpeg', 'image/webp']);

export class PictureError extends Error {
  readonly reason: 'unreadable' | 'tooLarge';

  constructor(reason: 'unreadable' | 'tooLarge') {
    super(reason);
    this.reason = reason;
  }
}

async function load(file: Blob): Promise<HTMLImageElement> {
  const url = URL.createObjectURL(file);
  try {
    const image = new Image();
    image.src = url;
    await image.decode();
    return image;
  } catch {
    throw new PictureError('unreadable');
  } finally {
    URL.revokeObjectURL(url);
  }
}

function draw(
  image: HTMLImageElement,
  side: number,
  type: string,
  quality: number,
): Promise<Blob | null> {
  // An SVG without a size of its own draws at the full side.
  const width = image.naturalWidth || side;
  const height = image.naturalHeight || side;
  const scale = Math.min(1, side / Math.max(width, height));
  const canvas = document.createElement('canvas');
  canvas.width = Math.max(1, Math.round(width * scale));
  canvas.height = Math.max(1, Math.round(height * scale));
  canvas.getContext('2d')?.drawImage(image, 0, 0, canvas.width, canvas.height);
  return new Promise((resolve) => canvas.toBlob(resolve, type, quality));
}

/** `file` as a team picture of `kind` the server takes. */
export async function preparePicture(
  file: File,
  kind: PictureKind,
): Promise<Blob> {
  const image = await load(file);
  const longest = Math.max(image.naturalWidth, image.naturalHeight);
  if (
    KEPT_TYPES.has(file.type) &&
    file.size <= PICTURE_MAX_BYTES &&
    longest > 0 &&
    longest <= PICTURE_MAX_SIDE
  )
    return file;
  // A logo keeps its transparency; a photo needs none.
  const type = kind === 'logo' ? 'image/png' : 'image/jpeg';
  for (const side of [DRAWN_SIDE[kind], DRAWN_SIDE[kind] / 2]) {
    const drawn = await draw(image, side, type, 0.85);
    if (drawn && drawn.size <= PICTURE_MAX_BYTES) return drawn;
  }
  throw new PictureError('tooLarge');
}
