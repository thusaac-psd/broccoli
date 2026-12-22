import { Faces } from '@broccoli/web-sdk/motion';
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
    again: at once after its first failure, before anything stands in for
    it, then at a slow pace. */
const FIRST_RETRY_MS = 250;
const RETRY_MS = 2_000;
/** How long a slate is awaited with nothing on screen before the fallback
    stands in for it. */
const STAND_IN_MS = 1_000;

type Loaded =
  | { at: string; slate: Slate }
  | { at: string; failed: true }
  | null;

/**
 * The `slate` scene: the version of the slate the show names, drawn whole.
 * Until it is read the one before it stays up, then dissolves into it. A
 * slate that is gone, or that two reads in a row could not get, draws
 * `fallback`, the text hold, as does one awaited for `STAND_IN_MS` with
 * nothing on screen. One that could not be read is asked for until it is.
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
    let failures = 0;
    const load = () =>
      read(id, version).then(
        (value) => {
          if (!live) return;
          const slate = readSlate((value as { slate?: unknown } | null)?.slate);
          setLoaded(slate ? { at, slate } : { at, failed: true });
        },
        () => {
          if (!live) return;
          failures += 1;
          // A version drawn already stays: what it says cannot have changed.
          if (failures > 1) {
            setLoaded((was) =>
              was?.at === at && 'slate' in was ? was : { at, failed: true },
            );
          }
          timer = setTimeout(
            () => void load(),
            failures === 1 ? FIRST_RETRY_MS : RETRY_MS,
          );
        },
      );
    void load();
    const standIn = setTimeout(
      () => setLoaded((was) => was ?? { at, failed: true }),
      STAND_IN_MS,
    );
    return () => {
      live = false;
      clearTimeout(standIn);
      clearTimeout(timer);
    };
  }, [read, id, version, at]);
  const drawn = loaded && 'slate' in loaded ? loaded.slate : null;
  useEffect(() => {
    if (drawn) want?.(slatePictures(drawn));
  }, [drawn, want]);

  const face =
    at === null || !source
      ? { id: 'hold', node: fallback }
      : loaded === null
        ? { id: null, node: null }
        : 'failed' in loaded
          ? { id: 'hold', node: fallback }
          : {
              id: loaded.at,
              node: (
                <SlateCanvas
                  slate={loaded.slate}
                  artwork={source.artwork}
                  {...data}
                  kit={source.kit}
                  floor={source.floor}
                  deliveries={source.deliveries}
                />
              ),
            };
  return (
    <Faces id={face.id} className="scene">
      {face.node}
    </Faces>
  );
}
