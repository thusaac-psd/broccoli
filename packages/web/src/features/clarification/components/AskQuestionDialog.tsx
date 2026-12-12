import type { Clarification } from '@broccoli/web-sdk/clarification';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Label,
  ShowMoreButton,
  useShowMore,
} from '@broccoli/web-sdk/ui';
import { ChevronDown, Lightbulb, MessageCircle } from 'lucide-react';
import { type ReactNode, useId, useMemo, useState } from 'react';

import { ClampedText } from '@/features/clarification/components/ClampedText';
import { ComposeMessageDialog } from '@/features/clarification/components/ComposeMessageDialog';
import {
  type ProblemChoice,
  ProblemPicker,
} from '@/features/clarification/components/problem-tags';
import {
  publishedAbout,
  rankByRelevance,
} from '@/features/clarification/queue';

/**
 * Asks the judges a question about one problem, or about the contest in
 * general. Before sending, it shows what the judges already published about
 * the chosen problem, since the answer is often there already.
 */
export function AskQuestionDialog({
  problems,
  clarifications,
  onSubmit,
  initialProblem,
  trigger,
}: {
  problems: readonly ProblemChoice[];
  /** Everything the asker can read, to find what was published already. */
  clarifications: readonly Clarification[];
  onSubmit: (content: string, problemId: number | null) => Promise<unknown>;
  /** The problem to start with, from a problem's page. */
  initialProblem?: number;
  trigger?: ReactNode;
}) {
  const { t } = useTranslation();
  const pickerId = useId();
  // Undefined until the asker picks: which problem a question is about is
  // what routes it to the right judge, so it is never guessed.
  const [problem, setProblem] = useState<number | null | undefined>(
    initialProblem,
  );
  const published =
    problem === undefined
      ? []
      : publishedAbout(clarifications, problem ?? 'general');

  return (
    <ComposeMessageDialog
      trigger={
        trigger ?? (
          <Button size="sm">
            <MessageCircle className="mr-1.5 h-3.5 w-3.5" />
            {t('clarification.ask.trigger')}
          </Button>
        )
      }
      title={t('clarification.ask.title')}
      placeholder={t('clarification.ask.placeholder')}
      hint={t('clarification.ask.hint')}
      submitLabel={t('clarification.send')}
      ready={problem !== undefined}
      onSubmit={(content) => onSubmit(content, problem ?? null)}
      onSent={() => setProblem(initialProblem)}
      below={(draft) =>
        published.length > 0 && (
          <AlreadyAnswered items={published} draft={draft} />
        )
      }
    >
      <div className="space-y-2">
        <Label htmlFor={pickerId}>{t('clarification.ask.about')}</Label>
        <ProblemPicker
          id={pickerId}
          choices={problems}
          value={problem}
          onChange={setProblem}
          generalLabel={t('clarification.problem.generalLong')}
          placeholder={t('clarification.ask.pickProblem')}
        />
      </div>
    </ComposeMessageDialog>
  );
}

const FIRST = 3;
const STEP = 10;

/** The published answer a contestant would read, or none yet. */
function answerOf(c: Clarification) {
  return c.replies.filter((r) => r.is_public).at(-1);
}

/**
 * What the judges already published about the chosen problem. There can be
 * dozens by the end of a contest, so the few closest to what the contestant
 * is typing come first, each cut to a few lines, and the rest wait behind
 * "Show more".
 */
function AlreadyAnswered({
  items,
  draft,
}: {
  items: readonly Clarification[];
  draft: string;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(true);
  const ranked = useMemo(
    () =>
      rankByRelevance(items, draft, (c) =>
        [c.content, answerOf(c)?.content ?? ''].join(' '),
      ),
    [items, draft],
  );
  const list = useShowMore(ranked, FIRST, { step: STEP });
  const typed = draft.trim().length > 0;
  return (
    <div className="rounded-md border border-amber-200 bg-amber-50 text-sm dark:border-amber-900 dark:bg-amber-950/40">
      <button
        type="button"
        className="flex w-full items-center gap-2 px-3 py-2 text-left font-medium text-amber-900 dark:text-amber-200"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <Lightbulb className="h-4 w-4 shrink-0" />
        <span className="flex-1">
          {t('clarification.ask.alreadyAnswered', { count: items.length })}
          {typed && items.length > FIRST && (
            <span className="block text-xs font-normal text-amber-800/80 dark:text-amber-200/70">
              {t('clarification.ask.closestFirst')}
            </span>
          )}
        </span>
        <ChevronDown
          className={`h-4 w-4 shrink-0 transition-transform ${open ? 'rotate-180' : ''}`}
        />
      </button>
      {open && (
        <div className="max-h-56 overflow-y-auto border-t border-amber-200 px-3 py-2 dark:border-amber-900">
          <ul className="space-y-3">
            {list.shown.map((c) => {
              const answer = answerOf(c);
              return (
                <li key={c.id} className="space-y-1">
                  <ClampedText
                    text={c.content}
                    lines={2}
                    className="text-foreground"
                  />
                  {answer && (
                    <ClampedText
                      text={answer.content}
                      lines={3}
                      className="border-l-2 border-amber-400/60 pl-2 text-muted-foreground"
                    />
                  )}
                </li>
              );
            })}
          </ul>
          <ShowMoreButton state={list} />
        </div>
      )}
    </div>
  );
}
