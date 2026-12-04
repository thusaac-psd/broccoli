import { Slot } from '@broccoli/web-sdk/slot';

import { Markdown } from '@/components/Markdown';

interface PageLayoutProps {
  pageId: string;
  /** A control before the title, such as a back link. Never a decorative icon. */
  leading?: React.ReactNode;
  title: string;
  subtitle?: string;
  actions?: React.ReactNode;
  contentClassName?: string;
  children: React.ReactNode;
}

export function PageLayout({
  pageId,
  leading,
  title,
  subtitle,
  actions,
  contentClassName,
  children,
}: PageLayoutProps) {
  return (
    <Slot name={`${pageId}.page`} as="div" className="p-4 md:p-6">
      <div className="sticky top-0 z-10 bg-background -mx-4 px-4 pt-3 -mt-4 md:-mx-6 md:px-6 md:pt-4 md:-mt-6 pb-3 mb-4 border-b">
        {/* The actions wrap below a title that needs the room, rather than
            squeezing it to a few characters a line on a phone. */}
        <Slot
          name={`${pageId}.header`}
          as="div"
          className="flex flex-wrap items-center gap-x-4 gap-y-2"
        >
          <div className="flex items-center gap-2 min-w-0">
            {leading}
            <Slot name={`${pageId}.header.title`} as="div" className="min-w-0">
              <h1 className="text-xl font-semibold tracking-tight md:text-2xl">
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
          <Markdown className="text-sm text-muted-foreground mt-1 max-h-24 overflow-y-auto">
            {subtitle}
          </Markdown>
        )}
      </div>
      <Slot
        name={`${pageId}.content`}
        as="div"
        className={contentClassName ?? 'flex flex-col gap-4'}
      >
        {children}
        <Slot
          name={`${pageId}.content.sidebar`}
          as="div"
          className="space-y-4"
        />
      </Slot>
    </Slot>
  );
}
