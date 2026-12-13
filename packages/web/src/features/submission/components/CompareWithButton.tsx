import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { isStaff } from '@broccoli/web-sdk/permissions';
import type { Submission } from '@broccoli/web-sdk/submission';
import {
  Button,
  Popover,
  PopoverContent,
  PopoverTrigger,
} from '@broccoli/web-sdk/ui';
import { GitCompareArrows } from 'lucide-react';
import { useState } from 'react';
import { useNavigate } from 'react-router';

import {
  comparePath,
  orderPair,
} from '@/features/submission/compare/compare-model';

import { ComparePicker } from './ComparePicker';

/**
 * Opens the compare page for this submission and one picked beside it. Only
 * staff see it; the compare page reads both submissions through the same
 * visibility rules as their own pages.
 */
export function CompareWithButton({
  submission,
  contestId,
}: {
  submission: Submission;
  contestId?: number;
}) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const navigate = useNavigate();
  const [open, setOpen] = useState(false);
  if (!user || !isStaff(user.permissions)) return null;

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button variant="outline" size="sm" className="h-8 shrink-0 gap-1.5">
          <GitCompareArrows className="h-4 w-4" aria-hidden />
          {t('submissionCompare.action')}
        </Button>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        className="w-[min(26rem,calc(100vw-1.5rem))] p-3"
      >
        <p className="mb-3 text-sm font-semibold">
          {t('submissionCompare.picker.title', { id: submission.id })}
        </p>
        {open && (
          <ComparePicker
            base={{
              id: submission.id,
              userId: submission.user_id,
              username: submission.username,
              problemId: submission.problem_id,
              problemTitle: submission.problem_title,
              contestId: submission.contest_id,
            }}
            current={[submission.id]}
            onPick={(other) => {
              setOpen(false);
              const [a, b] = orderPair(submission.id, other);
              void navigate(comparePath(a, b, contestId));
            }}
          />
        )}
      </PopoverContent>
    </Popover>
  );
}
