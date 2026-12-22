import type { Show } from '../contract.gen.ts';

/** The show before its first move, as a key reads it, with `part` of it set:
    what the unit tests build a show from. */
export const showOf = (part: Partial<Show> = {}): Show => ({
  version: 0,
  program: { scene: 'none', params: {} },
  preview: { scene: 'none', params: {} },
  previous: null,
  held: false,
  pinned_run: null,
  on_air_at_ms: null,
  manual_at_ms: null,
  aired: null,
  replay: null,
  changed_at_ms: null,
  ...part,
});
