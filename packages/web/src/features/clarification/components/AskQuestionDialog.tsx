import type { Clarification } from '@broccoli/web-sdk/clarification';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, Label } from '@broccoli/web-sdk/ui';
import { ChevronDown, Lightbulb, MessageCircle } from 'lucide-react';
import { type ReactNode, useId, useState } from 'react';

import { ComposeMessageDialog } from '@/features/clarification/components/ComposeMessageDialog';
import {
  type ProblemChoice,
  ProblemPicker,
} from '@/features/clarification/components/problem-tags';
import { publishedAbout } from '@/features/clarification/queue';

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
          <Button>
            <MessageCircle className="mr-2 h-4 w-4" />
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
      {published.length > 0 && <AlreadyAnswered items={published} />}
    </ComposeMessageDialog>
  );
}

function AlreadyAnswered({ items }: { items: readonly Clarification[] }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(true);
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
        </span>
        <ChevronDown
          className={`h-4 w-4 transition-transform ${open ? 'rotate-180' : ''}`}
        />
      </button>
      {open && (
        <ul className="max-h-48 space-y-2 overflow-y-auto border-t border-amber-200 px-3 py-2 dark:border-amber-900">
          {items.map((c) => {
            const answer = c.replies.filter((r) => r.is_public).at(-1);
            return (
              <li key={c.id} className="space-y-0.5">
                <p className="whitespace-pre-wrap text-foreground">
                  {c.content}
                </p>
                {answer && (
                  <p className="whitespace-pre-wrap text-muted-foreground">
                    {t('clarification.ask.answerPrefix', {
                      text: answer.content,
                    })}
                  </p>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
