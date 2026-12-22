import { useTranslation } from '@broccoli/web-sdk/i18n';
import type { NavPage } from '@broccoli/web-sdk/ui';
import { FileCode2 } from 'lucide-react';
import { useDeferredValue, useMemo } from 'react';

import {
  SEARCH_GROUPS,
  type SearchGroupId,
  type SearchRecord,
  type SearchRecords,
  useSearchRecords,
} from '@/features/search/hooks/use-search-records';
import { find, queryOf, score } from '@/features/search/match';

/** How many matches each group offers. */
const MATCHES = 6;

export interface SearchGroup {
  id: SearchGroupId | 'submissions';
  /** Names the group instead of its kind: the contest whose pages it lists. */
  title?: string;
  results: SearchRecord[];
}

/** A result that says by which of its other names it was found. */
function explained(record: SearchRecord, text: string): SearchRecord {
  const query = queryOf(text);
  if (!record.aliases || score(record.names, query, true) > 0) return record;
  const best = record.aliases
    .map((a) => ({ text: a.text, score: score([a.name], query, true) }))
    .sort((a, b) => b.score - a.score)
    .at(0);
  if (!best || best.score === 0) return record;
  return {
    ...record,
    detail: [best.text, record.detail].filter(Boolean).join(' · '),
  };
}

/** The groups `text` finds, the one with the best match first. */
function search(
  records: SearchRecords,
  text: string,
  seesLibrary: boolean,
): SearchGroup[] {
  const lists = SEARCH_GROUPS.map((id) =>
    records[id].map((record) => ({
      record,
      names: [...record.names, ...(record.aliases ?? []).map((a) => a.name)],
    })),
  );
  const terms = queryOf(text).terms;
  return find(lists, text)
    .map((found, i) => ({ id: SEARCH_GROUPS[i], found }))
    .map(({ id, found }) => ({
      id,
      found:
        id !== 'otherProblems'
          ? found
          : found.filter(({ record: { record } }) => {
              // The library lists a problem once by its title; here it is
              // for whoever names the contest along with the problem.
              const [label, title, contest] = record.names;
              const by = (names: typeof record.names) =>
                terms.some((term) => score(names, queryOf(term), true) > 0);
              return (
                by([label, title]) &&
                (!seesLibrary || (terms.length > 1 && by([contest])))
              );
            }),
    }))
    .filter(({ found }) => found.length > 0)
    .sort((a, b) => b.found[0].score - a.found[0].score)
    .map(({ id, found }) => ({
      id,
      results: found
        .slice(0, MATCHES)
        .map((f) => explained(f.record.record, text)),
    }));
}

/**
 * What `text` finds for the signed-in staff member among everything they may
 * open; before they type, the sidebar's `pages`.
 */
export function useStaffSearch(text: string, pages: NavPage[]) {
  const { t } = useTranslation();
  const {
    records,
    contestTitle,
    seesLibrary,
    seesSubmissions,
    loading,
    ...state
  } = useSearchRecords(pages);
  const typed = text.trim();
  // A slow machine keeps up with the typing and catches up on the results.
  const searched = useDeferredValue(typed);

  const groups = useMemo((): SearchGroup[] => {
    if (searched === '') {
      return [
        { id: 'contestPages', results: records.contestPages },
        { id: 'pages', results: records.pages },
      ];
    }
    const found = search(records, searched, seesLibrary);
    const id = /^#?(\d{1,9})$/.exec(searched)?.[1];
    if (id && seesSubmissions) {
      found.push({
        id: 'submissions',
        results: [
          {
            key: `submission:${id}`,
            label: t('search.openSubmission', { id }),
            icon: FileCode2,
            to: `/submissions/${id}`,
            names: [],
          },
        ],
      });
    }
    return found;
  }, [records, searched, seesLibrary, seesSubmissions, t]);

  return {
    ...state,
    groups: groups
      .filter((g) => g.results.length > 0)
      .map((g) =>
        g.id === 'contestPages' ? { ...g, title: contestTitle } : g,
      ),
    /** The results are not yet those of what is typed. */
    pending: typed !== '' && (loading || searched !== typed),
  };
}
