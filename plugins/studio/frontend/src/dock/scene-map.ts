// Which OBS scene goes with each scene the console takes: what the dock
// switches OBS to, so OBS needs no hands during the show.

import { SCENE_NAMES } from '../setup/obs.ts';
import { type Scene, SCENES } from '../shot.ts';

/**
 * What an OBS scene of the downloaded collection is for: `graphics` fills
 * the frame with the overlay; `studio` puts the overlay over the cameras.
 */
export type Role = 'graphics' | 'studio';

/** The role each scene asks for: the overlay draws nothing that fills the
    frame on `blank` and only a name bar on `lower-third`, so the cameras
    show. */
export const SCENE_ROLE: Record<Scene, Role> = {
  blank: 'studio',
  'lower-third': 'studio',
  board: 'graphics',
  team: 'graphics',
  split: 'graphics',
  stats: 'graphics',
  'first-solve': 'graphics',
  paused: 'graphics',
  hold: 'graphics',
  ceremony: 'graphics',
  slate: 'graphics',
  replay: 'graphics',
};

/** The names the downloaded collection gives the scenes of each role,
    with those of collections made before it named them in English. */
export const COLLECTION_NAMES: Record<Role, readonly string[]> = {
  graphics: [SCENE_NAMES.program, '节目'],
  studio: [SCENE_NAMES.desk, 'Studio', '演播室'],
};

/** Each scene's OBS scene, or null to leave OBS as it is. */
export type SceneMap = Record<Scene, string | null>;

/**
 * The map a dock starts with: each scene to the OBS scene whose name is one
 * of `names[role]` (the collection's names, in every language it is made
 * in), when OBS has one.
 */
export function defaultMap(
  obsScenes: readonly string[],
  names: Record<Role, readonly string[]>,
): SceneMap {
  const find = (role: Role) =>
    obsScenes.find((scene) => names[role].includes(scene)) ?? null;
  const byRole = { graphics: find('graphics'), studio: find('studio') };
  return Object.fromEntries(
    SCENES.map((scene) => [scene, byRole[SCENE_ROLE[scene]]]),
  ) as SceneMap;
}

/**
 * `saved` kept where it still names an OBS scene, filled from `fallback`
 * where it does not: a renamed or deleted scene is never switched to.
 */
export function usableMap(
  saved: Partial<Record<string, string | null>> | null,
  obsScenes: readonly string[],
  fallback: SceneMap,
): SceneMap {
  return Object.fromEntries(
    SCENES.map((scene) => {
      const chosen = saved?.[scene];
      if (chosen === null) return [scene, null];
      if (typeof chosen === 'string' && obsScenes.includes(chosen))
        return [scene, chosen];
      return [scene, fallback[scene]];
    }),
  ) as SceneMap;
}

/**
 * The OBS scene to cut to when the program becomes `scene`, or null for
 * none: unknown scenes and unmapped ones leave OBS alone, and so does a
 * program already on the right scene.
 */
export function cutTo(
  scene: string,
  map: SceneMap,
  obsProgram: string | null,
): string | null {
  if (!(SCENES as readonly string[]).includes(scene)) return null;
  const target = map[scene as Scene];
  return target && target !== obsProgram ? target : null;
}
