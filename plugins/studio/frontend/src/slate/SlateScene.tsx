import { type ReactNode, useEffect, useState } from 'react';

import type { DeliveryReader } from '../feed/deliveries.ts';
import type { Pictures } from '../feed/use-screen-feed.ts';
import type { Place } from './floor.ts';
import type { Kit } from './kit.ts';
import { readSlate, type Slate, slatePictures } from './model.ts';
import { SlateCanvas, type SlateData } from './SlateCanvas.tsx';

/** Where a screen reads slates and the pictures they draw. */
export interface SlateSource {
  /** Slate `id` at `version`: one version's slate never changes, so a
      source may answer from what it read before. Null when the slate or
      the version is gone; rejects when it could not be read, so asking
      again may answer. The same function while the source reads the same
      contest. */
  read: (id: number, version: number) => Promise<unknown>;
  /** The broadcast pictures loaded so far, by hash. */
  artwork: Pictures;
  /** Asks for these pictures to be loaded. */
  want: (hashes: string[]) => void;
  /** The contest's brand kit, read live. */
  kit: Kit;
  /** Where each team sits, read live; null until read. */
  floor: Place[] | null;
  /** The contest's delivery feeds, for a floor map that draws one; null
      where the screen reads none. */
  deliveries?: DeliveryReader | null;
}

/** How long a slate that could not be read waits before it is asked for
    again. */
const RETRY_MS = 2_000;

type Loaded =
  | { at: string; slate: Slate }
  | { at: string; failed: true }
  | null;

/**
 * The `slate` scene: the version of the slate the show names, drawn whole.
 * Until it loads, the frame stays as it was; a slate that is gone or could
 * not be read draws `fallback`, the text hold, and one that could not be
 * read is asked for until it is.
 */
export function SlateScene({
  id,
  version,
  source,
  data,
  fallback,
}: {
  id: number | null;
  version: number | null;
  source: SlateSource | undefined;
  data: SlateData;
  fallback: ReactNode;
}) {
  const at = id !== null && version !== null ? `${id}@${version}` : null;
  const [loaded, setLoaded] = useState<Loaded>(null);
  const read = source?.read;
  const want = source?.want;
  useEffect(() => {
    if (!read || id === null || version === null || at === null) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const load = () =>
      read(id, version).then(
        (value) => {
          if (!live) return;
          const slate = readSlate((value as { slate?: unknown } | null)?.slate);
          setLoaded(slate ? { at, slate } : { at, failed: true });
        },
        () => {
          if (!live) return;
          // A version drawn already stays: what it says cannot have changed.
          setLoaded((was) =>
            was?.at === at && 'slate' in was ? was : { at, failed: true },
          );
          timer = setTimeout(() => void load(), RETRY_MS);
        },
      );
    void load();
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [read, id, version, at]);
  const drawn = loaded && 'slate' in loaded ? loaded.slate : null;
  useEffect(() => {
    if (drawn) want?.(slatePictures(drawn));
  }, [drawn, want]);

  if (at === null || !source) return <>{fallback}</>;
  if (!loaded || loaded.at !== at) {
    // The previous slate stays up until the next one loads.
    return loaded && 'slate' in loaded ? (
      <SlateCanvas
        slate={loaded.slate}
        artwork={source.artwork}
        {...data}
        kit={source.kit}
        floor={source.floor}
        deliveries={source.deliveries}
      />
    ) : null;
  }
  if ('failed' in loaded) return <>{fallback}</>;
  return (
    <SlateCanvas
      slate={loaded.slate}
      artwork={source.artwork}
      {...data}
      kit={source.kit}
      floor={source.floor}
      deliveries={source.deliveries}
    />
  );
}
