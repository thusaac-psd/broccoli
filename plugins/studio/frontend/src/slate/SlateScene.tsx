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
      source may answer from what it read before. Rejects when the slate
      or the version is gone. */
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

type Loaded =
  | { at: string; slate: Slate }
  | { at: string; failed: true }
  | null;

/**
 * The `slate` scene: the version of the slate the show names, drawn whole.
 * Until it loads, the frame stays as it was; a slate that is gone or does
 * not read draws `fallback`, the text hold.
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
  useEffect(() => {
    if (!source || id === null || version === null || at === null) return;
    let live = true;
    source.read(id, version).then(
      (value) => {
        if (!live) return;
        const slate = readSlate((value as { slate?: unknown })?.slate);
        if (slate) {
          source.want(slatePictures(slate));
          setLoaded({ at, slate });
        } else {
          setLoaded({ at, failed: true });
        }
      },
      () => {
        if (live) setLoaded({ at, failed: true });
      },
    );
    return () => {
      live = false;
    };
  }, [source, id, version, at]);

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
