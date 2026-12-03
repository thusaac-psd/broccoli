import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { ArrowLeft } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';

import { useProblemReadiness } from '@/features/admin/hooks/use-readiness';
import {
  EDITOR_SECTIONS,
  type EditorSection,
  editorSectionElementId,
  editorSectionOfHash,
  sectionInView,
  sectionsNeedingWork,
} from '@/features/problem/editor-sections';
import { useEditorSectionTitles } from '@/features/problem/hooks/use-editor-section-titles';

import { ProblemEditForm } from './ProblemEditForm';

interface ProblemEditTabProps {
  problemId: number;
  onBack: () => void;
}

/** How far below the header a section counts as reached. */
const REACHED_PX = 96;
/** How long the scroll rests before a jump counts as over. */
const SETTLE_MS = 150;

/**
 * The problem editor: a header that holds the way back and a link to each
 * section, marking the one in view and those that still need work, over the
 * sections, which scroll beneath it. A section named in the address
 * (`?tab=edit#tests`) opens in view.
 */
export function ProblemEditTab({ problemId, onBack }: ProblemEditTabProps) {
  const { t } = useTranslation();
  const titles = useEditorSectionTitles();
  const header = useRef<HTMLElement>(null);
  const [current, setCurrent] = useState<EditorSection>(
    () => editorSectionOfHash(window.location.hash) ?? 'statement',
  );
  // While a jump scrolls, the section it jumps to stays current.
  const jumping = useRef<EditorSection | null>(null);
  const readiness = useProblemReadiness(problemId);
  const needsWork = sectionsNeedingWork(readiness.data);

  // Whether the current jump has landed a second time already.
  const relanded = useRef(false);
  const goTo = useCallback((section: EditorSection) => {
    const target = document.getElementById(editorSectionElementId(section));
    if (!target) return;
    jumping.current = section;
    relanded.current = false;
    setCurrent(section);
    window.history.replaceState(
      window.history.state,
      '',
      `${window.location.pathname}${window.location.search}#${section}`,
    );
    // Each section keeps clear of the header (its `scroll-margin-top`).
    target.scrollIntoView({ behavior: 'smooth', block: 'start' });
  }, []);

  // Follow the scroll, of the page or of whatever holds the editor: the
  // section in view is the current one.
  useEffect(() => {
    let frame = 0;
    const update = () => {
      frame = 0;
      const bar = header.current;
      if (!bar) return;
      const below = bar.getBoundingClientRect().bottom;
      const tops = EDITOR_SECTIONS.flatMap((section) => {
        const element = document.getElementById(
          editorSectionElementId(section),
        );
        return element
          ? [{ section, top: element.getBoundingClientRect().top - below }]
          : [];
      });
      const last = document.getElementById(
        editorSectionElementId(EDITOR_SECTIONS[EDITOR_SECTIONS.length - 1]),
      );
      // The end is reached once the last section's bottom is in view.
      const atEnd =
        !!last && last.getBoundingClientRect().bottom <= window.innerHeight + 2;
      const inView = sectionInView(tops, 0, atEnd, REACHED_PX);
      if (jumping.current) {
        // The jump is over once its section is the one in view.
        if (inView === jumping.current) jumping.current = null;
        return;
      }
      if (inView) setCurrent(inView);
    };
    // A jump also ends once the scroll settles, wherever it landed: content
    // still loading above may have moved its section, and the scroll is
    // followed again from there.
    let settle: ReturnType<typeof setTimeout> | undefined;
    const settled = () => {
      const target = jumping.current;
      jumping.current = null;
      update();
      if (target && !relanded.current) {
        // Land once more on a section that moved while the page scrolled.
        relanded.current = true;
        const element = document.getElementById(editorSectionElementId(target));
        const bar = header.current;
        if (
          element &&
          bar &&
          Math.abs(
            element.getBoundingClientRect().top -
              bar.getBoundingClientRect().bottom,
          ) > REACHED_PX
        ) {
          jumping.current = target;
          setCurrent(target);
          element.scrollIntoView({ behavior: 'smooth', block: 'start' });
        }
      }
    };
    const onScroll = () => {
      if (!frame) frame = requestAnimationFrame(update);
      clearTimeout(settle);
      if (jumping.current) settle = setTimeout(settled, SETTLE_MS);
    };
    // A wheel, touch or key by the reader ends a jump early.
    const endJump = () => {
      jumping.current = null;
    };
    const capture = { capture: true, passive: true } as const;
    document.addEventListener('scroll', onScroll, capture);
    window.addEventListener('wheel', endJump, { passive: true });
    window.addEventListener('touchmove', endJump, { passive: true });
    window.addEventListener('keydown', endJump);
    return () => {
      document.removeEventListener('scroll', onScroll, capture);
      window.removeEventListener('wheel', endJump);
      window.removeEventListener('touchmove', endJump);
      window.removeEventListener('keydown', endJump);
      if (frame) cancelAnimationFrame(frame);
      clearTimeout(settle);
    };
  }, []);

  // A section the address names is scrolled to once it has rendered.
  const opened = useRef(false);
  const onSectionsReady = useCallback(() => {
    if (opened.current) return;
    opened.current = true;
    const section = editorSectionOfHash(window.location.hash);
    if (section) goTo(section);
  }, [goTo]);

  // The current section's link stays in view where the nav scrolls sideways.
  const nav = useRef<HTMLElement>(null);
  useEffect(() => {
    nav.current
      ?.querySelector('[aria-current="location"]')
      ?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }, [current]);

  // A section link followed while the editor is open (back, forward, a
  // pasted address) scrolls to it.
  useEffect(() => {
    const onHashChange = () => {
      const section = editorSectionOfHash(window.location.hash);
      if (section) goTo(section);
    };
    window.addEventListener('hashchange', onHashChange);
    return () => window.removeEventListener('hashchange', onHashChange);
  }, [goTo]);

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header
        ref={header}
        role="region"
        aria-label={t('admin.editor.header')}
        className="sticky top-0 z-20 flex shrink-0 items-center gap-2 border-b bg-background px-4 py-1.5 md:px-6"
      >
        <Button
          variant="ghost"
          size="sm"
          onClick={onBack}
          className="-ml-2 h-8 shrink-0 gap-1.5 text-sm font-semibold text-foreground hover:text-foreground"
        >
          <ArrowLeft className="h-3.5 w-3.5" />
          <span className="sr-only sm:not-sr-only">
            {t('problem.backToDescription')}
          </span>
        </Button>
        <span aria-hidden className="h-5 w-px shrink-0 bg-border" />
        <nav
          ref={nav}
          aria-label={t('admin.editor.sections')}
          className="-my-1.5 min-w-0 flex-1 overflow-x-auto [scrollbar-width:none]"
        >
          <ul className="flex w-max items-center gap-0.5 py-1.5">
            {EDITOR_SECTIONS.map((section) => {
              const isCurrent = section === current;
              const attention = needsWork.has(section);
              return (
                <li key={section}>
                  <a
                    href={`#${section}`}
                    aria-current={isCurrent ? 'location' : undefined}
                    onClick={(event) => {
                      event.preventDefault();
                      goTo(section);
                    }}
                    className={`relative inline-flex h-8 items-center gap-1.5 rounded-md px-3 text-sm whitespace-nowrap transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring ${
                      isCurrent
                        ? 'bg-muted font-semibold text-foreground'
                        : 'text-muted-foreground hover:bg-muted/60 hover:text-foreground'
                    }`}
                  >
                    {titles[section]}
                    {attention && (
                      <>
                        <span
                          aria-hidden
                          className="h-1.5 w-1.5 rounded-full bg-amber-500"
                        />
                        <span className="sr-only">
                          {t('admin.editor.needsAttention')}
                        </span>
                      </>
                    )}
                  </a>
                </li>
              );
            })}
          </ul>
        </nav>
      </header>
      <div className="flex-1 overflow-y-auto p-4 md:p-6">
        <div className="mx-auto max-w-4xl">
          <ProblemEditForm
            problemId={problemId}
            onFix={goTo}
            onReady={onSectionsReady}
          />
        </div>
      </div>
    </div>
  );
}
