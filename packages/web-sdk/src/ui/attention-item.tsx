import { ChevronRight } from 'lucide-react';
import * as React from 'react';

import { cn } from '@/utils';

export interface AttentionItemProps {
  icon: React.ComponentType<{ className?: string }>;
  /** What waits, with its count: "3 questions waiting". */
  label: string;
  /** What tells how urgent it is: how long it waited, where it is. */
  detail?: string;
  /** Something is broken or overdue, not only waiting. */
  urgent?: boolean;
  /**
   * Where it is dealt with: a link such as react-router's `<Link to="…" />`,
   * or a `<button>`, without children: the row is put inside it.
   */
  children: React.ReactElement<{
    children?: React.ReactNode;
    className?: string;
  }>;
}

/**
 * One line of a contest's "Needs attention" list, for staff. The host's own
 * lines and every plugin's (slot `contest-overview.attention`) use it. Render
 * nothing while there is nothing to do: the list says so by itself once no
 * line is left.
 */
export function AttentionItem({
  icon: Icon,
  label,
  detail,
  urgent = false,
  children,
}: AttentionItemProps) {
  return (
    <li>
      {React.cloneElement(
        children,
        {
          className: cn(
            'flex w-full items-center gap-3 px-3 py-2.5 text-left text-sm transition-colors hover:bg-muted/50',
          ),
        },
        <>
          <Icon
            className={cn(
              'size-4 shrink-0',
              urgent
                ? 'text-red-600 dark:text-red-400'
                : 'text-muted-foreground',
            )}
          />
          <span className="flex min-w-0 flex-1 flex-wrap items-baseline gap-x-3">
            <span className="font-medium">{label}</span>
            {detail && (
              <span
                className={cn(
                  urgent
                    ? 'text-red-600 dark:text-red-400'
                    : 'text-muted-foreground',
                )}
              >
                {detail}
              </span>
            )}
          </span>
          <ChevronRight className="size-4 shrink-0 text-muted-foreground" />
        </>,
      )}
    </li>
  );
}
