import type { ApiSchemas } from '@broccoli/web-sdk/api';

type ProblemReadiness = ApiSchemas['ProblemReadiness'];
type ReadinessIssue = ApiSchemas['ReadinessIssue'];

/** The problem editor's sections, in the order a setter fills them in. */
export const EDITOR_SECTIONS = [
  'statement',
  'attachments',
  'tests',
  'judging',
  'settings',
] as const;

export type EditorSection = (typeof EDITOR_SECTIONS)[number];

/**
 * Where a problem is edited: its one-page editor, inside the contest when it
 * was reached from one, open at `section` when given.
 */
export function problemEditorPath(
  problemId: number,
  { contestId, section }: { contestId?: number; section?: EditorSection } = {},
): string {
  const contest = contestId === undefined ? '' : `/contests/${contestId}`;
  const hash = section ? `#${section}` : '';
  return `${contest}/problems/${problemId}?tab=edit${hash}`;
}

/** The id of a section's element, which its nav link and the address name. */
export function editorSectionElementId(section: EditorSection): string {
  return `problem-${section}`;
}

/** The section an address hash (`#tests`) names, if any. */
export function editorSectionOfHash(hash: string): EditorSection | null {
  const name = hash.replace(/^#/, '');
  return EDITOR_SECTIONS.find((section) => section === name) ?? null;
}

/**
 * The section where a readiness issue is fixed: the statement form holds the
 * problem's type, checker format and languages, the plugin settings what its
 * plugins read, its checker source among them. `null` for an
 * issue no problem section fixes (a contest's).
 */
export function editorSectionOf(issue: ReadinessIssue): EditorSection | null {
  switch (issue.code) {
    case 'no_test_cases':
      return 'tests';
    case 'no_provider':
      return issue.provides === 'checker_language' ? 'settings' : 'statement';
    case 'no_checker_source':
    case 'plugin_closed':
    case 'configs_unchecked':
      return 'settings';
    case 'no_problems':
    case 'not_activated':
    case 'no_participants':
      return null;
  }
}

/** The sections a problem's readiness says still need something. */
export function sectionsNeedingWork(
  readiness: ProblemReadiness | undefined,
): Set<EditorSection> {
  const sections = new Set<EditorSection>();
  if (!readiness) return sections;
  for (const issue of readiness.issues) {
    const section = editorSectionOf(issue);
    if (section) sections.add(section);
  }
  if (readiness.config_issues.length > 0) sections.add('settings');
  return sections;
}

/**
 * The section the reader is in: the last one whose top has scrolled to
 * within `offset` of the container's top, or the last section once the
 * container is scrolled to its end (a short last section never reaches the
 * top). `tops` are the sections' offsets from the top of the scrolled
 * content, in section order.
 */
export function sectionInView(
  tops: readonly { section: EditorSection; top: number }[],
  scrollTop: number,
  atEnd: boolean,
  offset: number,
): EditorSection | null {
  if (tops.length === 0) return null;
  if (atEnd) return tops[tops.length - 1].section;
  let current = tops[0].section;
  for (const { section, top } of tops) {
    if (top - scrollTop <= offset) current = section;
  }
  return current;
}
