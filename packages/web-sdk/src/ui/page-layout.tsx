import type { ReactNode } from 'react';

import { Slot } from '@/slot/Slot';
import { BackButton, type BackTarget } from '@/ui/back-button';

export interface PageLayoutProps {
  /** Names the page's slots (`<pageId>.page`, `.header`, `.content`). */
  pageId: string;
  /**
   * The parent page, for a page reached from another rather than from the
   * sidebar: an arrow before the title leads there.
   */
  back?: BackTarget;
  /** A control before the title. Never a decorative icon. */
  leading?: ReactNode;
  title: ReactNode;
  /** A line under the title; plain text or rendered Markdown. */
  subtitle?: ReactNode;
  actions?: ReactNode;
  contentClassName?: string;
  children: ReactNode;
}

/**
 * Every page's frame, the host's and each plugin's alike: a sticky header
 * with the title and its actions, then the content, at the same padding and
 * width everywhere, so moving between pages never shifts the layout.
 */
export function PageLayout({
  pageId,
  back,
  leading,
  title,
  subtitle,
  actions,
  contentClassName,
  children,
}: PageLayoutProps) {
  return (
    <Slot name={`${pageId}.page`} as="div" className="p-4 md:p-6">
      <div className="sticky top-0 z-10 -mx-4 -mt-4 mb-4 border-b bg-background px-4 pb-3 pt-3 md:-mx-6 md:-mt-6 md:px-6 md:pt-4">
        {/* The actions wrap below a title that needs the room, rather than
            squeezing it to a few characters a line on a phone. */}
        <Slot
          name={`${pageId}.header`}
          as="div"
          className="flex min-h-9 flex-wrap items-center gap-x-4 gap-y-2"
        >
          <div className="flex min-w-0 items-center gap-2">
            {back && <BackButton {...back} />}
            {leading}
            <Slot name={`${pageId}.header.title`} as="div" className="min-w-0">
              <h1 className="truncate text-xl font-semibold tracking-tight md:text-2xl">
                {title}
              </h1>
            </Slot>
          </div>
          {/* On a phone the actions take their own row under the title, from
              its left edge; from sm up they sit at the right of the title. */}
          {actions && (
            <div className="w-full sm:ml-auto sm:w-auto sm:max-w-full">
              {actions}
            </div>
          )}
        </Slot>
        {subtitle && (
          <div className="mt-1 max-h-24 overflow-y-auto text-sm text-muted-foreground">
            {subtitle}
          </div>
        )}
      </div>
      <Slot
        name={`${pageId}.content`}
        as="div"
        className={contentClassName ?? 'flex flex-col gap-4'}
      >
        {children}
        {/* Hidden while no plugin fills it, so it adds no gap below the
            page's content. */}
        <Slot
          name={`${pageId}.content.sidebar`}
          as="div"
          className="space-y-4 empty:hidden"
        />
      </Slot>
    </Slot>
  );
}
