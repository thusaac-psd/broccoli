import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, Label } from '@broccoli/web-sdk/ui';
import { Megaphone } from 'lucide-react';
import { useId, useState } from 'react';

import { ComposeMessageDialog } from '@/features/clarification/components/ComposeMessageDialog';
import {
  type ProblemChoice,
  ProblemPicker,
} from '@/features/clarification/components/problem-tags';

/**
 * Broadcasts to every participant. It pops up on every contestant's screen,
 * on whatever page of the contest they are, until they dismiss it. Tied to
 * a problem, it also shows on that problem's page.
 */
export function PostAnnouncementDialog({
  problems,
  onSubmit,
}: {
  problems: readonly ProblemChoice[];
  onSubmit: (content: string, problemId: number | null) => Promise<unknown>;
}) {
  const { t } = useTranslation();
  const pickerId = useId();
  const [problem, setProblem] = useState<number | null>(null);
  return (
    <ComposeMessageDialog
      trigger={
        <Button variant="outline" size="sm">
          <Megaphone className="mr-1.5 h-3.5 w-3.5" />
          {t('clarification.announce.trigger')}
        </Button>
      }
      title={t('clarification.announce.title')}
      placeholder={t('clarification.announce.placeholder')}
      hint={t('clarification.announce.hint')}
      submitLabel={t('clarification.announce.submit')}
      onSubmit={(content) => onSubmit(content, problem)}
      onSent={() => setProblem(null)}
    >
      <div className="space-y-2">
        <Label htmlFor={pickerId}>{t('clarification.announce.about')}</Label>
        <ProblemPicker
          id={pickerId}
          choices={problems}
          value={problem}
          onChange={setProblem}
          generalLabel={t('clarification.announce.wholeContest')}
        />
      </div>
    </ComposeMessageDialog>
  );
}
