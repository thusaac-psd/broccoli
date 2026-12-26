import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import type { Contest } from '@broccoli/web-sdk/contest';
import { loadedData, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { SUBMISSION_REJUDGE } from '@broccoli/web-sdk/permissions';
import { Button } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { PauseCircle } from 'lucide-react';
import { useState } from 'react';

import { HoldDialog } from '@/features/ops/components/HoldDialog';
import { staffAlertsQuery } from '@/features/ops/staff-alerts';

/**
 * Holds judging of one of a running contest's problems, for who may release
 * the hold: a judge who finds a wrong test acts from the contest itself.
 */
export function ContestHoldControl({ contest }: { contest: Contest }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const apiClient = useApiClient();
  const [open, setOpen] = useState(false);
  const allowed = !!user?.permissions.includes(SUBMISSION_REJUDGE);
  // Only to mark what is held already: without an answer every problem can
  // still be picked, and holding a held one again only replaces its reason.
  const query = useQuery({
    ...staffAlertsQuery(apiClient),
    enabled: open && allowed,
  });
  const alerts = loadedData(useQueryState(query));

  if (contest.phase !== 'running' || !allowed) return null;

  return (
    <>
      <Button
        variant="ghost"
        size="sm"
        className="h-8 w-full justify-start gap-2 text-xs"
        onClick={() => setOpen(true)}
      >
        <PauseCircle className="h-3.5 w-3.5" />
        {t('ops.hold.button')}
      </Button>
      <HoldDialog
        open={open}
        onOpenChange={setOpen}
        holds={alerts?.holds ?? []}
        contest={contest}
      />
    </>
  );
}
