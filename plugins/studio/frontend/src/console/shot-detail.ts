// What a shot is about, in names: for the show log and the MC's "next".
// Kept apart from React so it unit-tests.
import type { BoardFeed, Shot } from '../feed/types.ts';
import { readTeams } from '../split.ts';

/**
 * The teams `shot` shows, the problem, the person or the slate it names, as
 * `board` and `slates` call them; null for a shot of nothing in particular.
 * A team the board does not list is named by its number.
 */
export function shotDetail(
  shot: Shot,
  board: BoardFeed | null,
  slates: readonly { id: number; name: string }[] | null = null,
): string | null {
  const { team, around, teams, problem, name, slate } = shot.params;
  const ids = [
    ...[team, around].filter((id) => typeof id === 'number'),
    ...readTeams(teams),
  ];
  const parts: string[] = ids.map(
    (id) =>
      board?.rows.find((row) => row.user_id === id)?.display_name ?? `#${id}`,
  );
  for (const text of [problem, name]) {
    if (typeof text === 'string' && text) parts.push(text);
  }
  const drawn = slates?.find((each) => each.id === slate);
  if (drawn) parts.push(drawn.name);
  return parts.length > 0 ? parts.join(' · ') : null;
}
