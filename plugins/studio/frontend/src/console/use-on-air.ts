import { useMemo, useState } from 'react';

import type { Show } from '../feed/types.ts';
import type { SceneShot } from '../shot.ts';
import { shotName } from '../ShotFrame.tsx';
import type { OnAir } from './model.ts';

/**
 * What is on air, as the overlays name it, and since when: the grace an
 * overlay has to follow runs from the change of the shot, never from a move
 * that leaves it on air (a preview, a hold). A replay's end puts back a shot
 * with the time it first went on air, so the change this page saw counts too.
 */
export function useOnAir(
  show: Show | null,
  program: SceneShot,
  nowMs: number,
): OnAir | null {
  const showing = show ? shotName(program) : null;
  const [seen, setSeen] = useState<{
    showing: string | null;
    atMs: number | null;
  }>({ showing, atMs: null });
  if (showing !== seen.showing) {
    setSeen({ showing, atMs: seen.showing === null ? null : nowMs });
  }
  const since = Math.max(show?.on_air_at_ms ?? 0, seen.atMs ?? 0);
  return useMemo(
    () => (showing === null ? null : { showing, sinceMs: since || null }),
    [showing, since],
  );
}
