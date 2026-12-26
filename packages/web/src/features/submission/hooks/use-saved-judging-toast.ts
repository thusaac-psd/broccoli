import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  SUBMISSION_REJUDGE,
  SUBMISSION_VIEW_ALL,
} from '@broccoli/web-sdk/permissions';
import { useCallback } from 'react';
import { useNavigate } from 'react-router';
import { toast } from 'sonner';

/**
 * Says that something a problem is judged by was saved (its tests, limits,
 * checker or plugin settings). What was judged before keeps its result until
 * a rejudge, which nothing else on the page says, so someone who may rejudge
 * is offered the problem's submissions.
 */
export function useSavedJudgingToast(): (
  problemId: number,
  message: string,
) => void {
  const { t } = useTranslation();
  const { user } = useAuth();
  const navigate = useNavigate();
  const canRejudge =
    !!user?.permissions.includes(SUBMISSION_REJUDGE) &&
    user.permissions.includes(SUBMISSION_VIEW_ALL);
  return useCallback(
    (problemId, message) => {
      toast.success(
        message,
        canRejudge
          ? {
              action: {
                label: t('admin.rejudgeSubmissions'),
                onClick: () =>
                  void navigate(`/admin/submissions?problem=${problemId}`),
              },
            }
          : undefined,
      );
    },
    [canRejudge, navigate, t],
  );
}
