import type { ControlledServerTableState } from '@broccoli/web-sdk/hooks';
import { useState } from 'react';

import type { ExportKind, PairFilters } from '../types';
import { matchQuery, pairQuery } from './query';

/** The table and its export share the search box and current sort order. */
export function useResultTable(filters: PairFilters, kind: ExportKind) {
  const [state, setState] = useState<
    ControlledServerTableState & { filters: PairFilters }
  >({
    filters,
    page: 1,
    search: '',
    sortBy: kind === 'pairs' ? 'similarity' : undefined,
    sortOrder: 'desc',
  });
  const listQuery = kind === 'pairs' ? pairQuery : matchQuery;
  return {
    query: listQuery(filters, {
      search: state.search,
      sort_by: state.sortBy,
      sort_order: state.sortOrder,
    }),
    controls: {
      state: { ...state, page: state.filters === filters ? state.page : 1 },
      onPageChange: (page: number) => setState({ ...state, filters, page }),
      onSearchChange: (search: string) =>
        setState({ ...state, filters, page: 1, search }),
      onSortChange: (sortBy: string | undefined, sortOrder: 'asc' | 'desc') =>
        setState({ ...state, filters, page: 1, sortBy, sortOrder }),
    },
  };
}
