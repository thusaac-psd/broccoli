import {
  type ComponentType,
  createContext,
  use,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useState,
} from 'react';

/** A page some sidebar item leads to. */
export interface NavPage {
  id: string;
  label: string;
  icon: ComponentType<{ className?: string }>;
  /** Where the item's link goes. */
  to: string;
}

type Collect = (page: NavPage) => () => void;

/**
 * Set around sidebar items that are listed elsewhere instead of drawn: each
 * tells it its page, and takes it back when it unmounts.
 */
export const NavPagesContext = createContext<Collect | null>(null);

/**
 * The pages of the sidebar items under `<NavPagesContext value={collect}>`:
 * the host's and every plugin's alike, each there only while its own item
 * would show it.
 */
export function useNavPages(): { pages: NavPage[]; collect: Collect } {
  const [byId, setById] = useState<ReadonlyMap<string, NavPage>>(new Map());
  const collect = useCallback<Collect>((page) => {
    setById((prev) => new Map(prev).set(page.id, page));
    return () =>
      setById((prev) => {
        const next = new Map(prev);
        next.delete(page.id);
        return next;
      });
  }, []);
  const pages = useMemo(() => [...byId.values()], [byId]);
  return { pages, collect };
}

/** Tells the surrounding collector, if there is one, of an item's page. */
export function useCollectedPage(page: Omit<NavPage, 'id'>): boolean {
  const collect = use(NavPagesContext);
  const id = useId();
  const { label, icon, to } = page;
  useEffect(
    () => (to ? collect?.({ id, label, icon, to }) : undefined),
    [collect, id, label, icon, to],
  );
  return collect !== null;
}
