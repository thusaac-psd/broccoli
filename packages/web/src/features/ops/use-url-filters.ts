import { useCallback, useEffect, useRef, useState } from 'react';
import { useSearchParams } from 'react-router';

import { useDebounced } from './use-debounced';

/**
 * A drill-down tab's filters, kept in the page's URL, so another tab, an
 * alert or a hold links straight to what it is about, and a reload keeps
 * them. `search` is what the box holds, `q` what the list is asked with.
 */
export function useUrlFilters() {
  const [params, setParams] = useSearchParams();
  const inUrl = params.get('q') ?? '';
  const [search, setSearch] = useState(inUrl);
  const q = useDebounced(search.trim());
  const setParam = useCallback(
    (key: string, value: string | null) =>
      setParams(
        (current) => {
          const next = new URLSearchParams(current);
          if (value) next.set(key, value);
          else next.delete(key);
          return next;
        },
        { replace: true, preventScrollReset: true },
      ),
    [setParams],
  );
  // Only a change of the search itself writes it: the tab being left drops
  // it from the URL, and that must not write it back.
  const written = useRef(q);
  useEffect(() => {
    if (written.current === q) return;
    written.current = q;
    setParam('q', q || null);
  }, [q, setParam]);
  // A link followed while the tab is open brings its own search, or none.
  useEffect(() => {
    if (written.current === inUrl) return;
    written.current = inUrl;
    setSearch(inUrl);
  }, [inUrl]);
  return { params, setParam, search, setSearch, q };
}
