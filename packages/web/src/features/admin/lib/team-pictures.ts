/**
 * Which team each picture file of a batch belongs to, by its name: a
 * school's logo named after the school goes to every team of that school,
 * and a photo named after a team's username (or its short or display name,
 * when only one team has it) goes to that team.
 */

/** A team's two pictures: its school's logo and its own photo. */
export const PICTURE_KINDS = ['logo', 'photo'] as const;
export type PictureKind = (typeof PICTURE_KINDS)[number];

/** A team as the roster lists it, for matching picture files by name. */
export interface PictureTeam {
  user_id: number;
  username: string;
  display_name: string;
  organization?: string | null;
  short_name?: string | null;
}

/** Who a file's name points to. */
export type PictureTarget =
  | { by: 'school'; name: string }
  | { by: 'team'; username: string };

export type PictureMatch<F> =
  | { file: F; target: PictureTarget; userIds: number[] }
  /** No team or school is named so; or an earlier file already names them. */
  | { file: F; target: null; reason: 'noMatch' | 'duplicate' };

/** The file's name without folders or its last extension. */
export function fileStem(name: string): string {
  const base = name.split(/[\\/]/).pop() ?? name;
  const dot = base.lastIndexOf('.');
  return dot > 0 ? base.slice(0, dot) : base;
}

/** How names compare: width, case and runs of spaces do not count. */
function nameKey(name: string): string {
  return name.normalize('NFKC').trim().replace(/\s+/g, ' ').toLowerCase();
}

/** Teams by one of their names, keeping only names one team has. */
function uniqueBy(
  teams: PictureTeam[],
  name: (team: PictureTeam) => string | null | undefined,
): Map<string, PictureTeam> {
  const found = new Map<string, PictureTeam | null>();
  for (const team of teams) {
    const value = name(team);
    if (!value) continue;
    const key = nameKey(value);
    found.set(key, found.has(key) ? null : team);
  }
  const unique = new Map<string, PictureTeam>();
  for (const [key, team] of found) if (team) unique.set(key, team);
  return unique;
}

/**
 * Matches each of `files` to the teams its name points to, in file order.
 * A logo names a school (every team that comes from it) or one team; a
 * photo names one team. A file that names teams an earlier file already
 * named is a duplicate, so one upload never sets a team's picture twice.
 */
export function matchPictures<F extends { name: string }>(
  files: F[],
  kind: PictureKind,
  teams: PictureTeam[],
): PictureMatch<F>[] {
  const schools = new Map<string, { name: string; userIds: number[] }>();
  if (kind === 'logo') {
    for (const team of teams) {
      if (!team.organization) continue;
      const key = nameKey(team.organization);
      const school = schools.get(key) ?? {
        name: team.organization,
        userIds: [],
      };
      school.userIds.push(team.user_id);
      schools.set(key, school);
    }
  }
  const byUsername = uniqueBy(teams, (team) => team.username);
  const byShortName = uniqueBy(teams, (team) => team.short_name);
  const byDisplayName = uniqueBy(teams, (team) => team.display_name);

  const taken = new Set<number>();
  return files.map((file) => {
    const key = nameKey(fileStem(file.name));
    const school = schools.get(key);
    const team =
      byUsername.get(key) ?? byShortName.get(key) ?? byDisplayName.get(key);
    let target: PictureTarget;
    let userIds: number[];
    if (school) {
      target = { by: 'school', name: school.name };
      userIds = school.userIds;
    } else if (team) {
      target = { by: 'team', username: team.username };
      userIds = [team.user_id];
    } else {
      return { file, target: null, reason: 'noMatch' };
    }
    if (userIds.some((id) => taken.has(id)))
      return { file, target: null, reason: 'duplicate' };
    for (const id of userIds) taken.add(id);
    return { file, target, userIds };
  });
}
