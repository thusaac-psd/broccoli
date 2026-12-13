import { ArrowLeft } from 'lucide-react';
import { cloneElement, type ReactElement } from 'react';

import { Button } from '@/ui/button';

/** Where a page's back button goes: its parent page. */
export interface BackTarget {
  /** Names the parent, such as "Back to submissions": the tooltip and name. */
  label: string;
  /**
   * The link, such as react-router's `<Link to="…" />`, without children:
   * the button gives it its arrow.
   */
  link: ReactElement<{ children?: unknown }>;
}

/**
 * The arrow before a page's title that leads to its parent page, the same on
 * every page that has one. `PageLayout`'s `back` renders it.
 */
export function BackButton({ label, link }: BackTarget) {
  return (
    <Button
      asChild
      variant="ghost"
      size="icon"
      aria-label={label}
      className="-ml-2 h-8 w-8 shrink-0 text-muted-foreground hover:text-foreground"
    >
      {cloneElement(link, { children: <ArrowLeft className="h-4 w-4" /> })}
    </Button>
  );
}
