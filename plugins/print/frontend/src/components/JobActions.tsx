import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, WithTooltip } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import {
  Ban,
  CheckCircle2,
  Code2,
  Crosshair,
  type LucideIcon,
  RotateCcw,
} from 'lucide-react';

import type { PrinterChoice } from '../lib/printers';
import type { PrintJob } from '../types';
import { PrinterSelect } from './PrinterSelect';

/** What the person may do to one job; the rows' buttons call these. */
export interface JobHandlers {
  viewCode: (job: PrintJob) => void;
  approve: (job: PrintJob) => void;
  reprint: (job: PrintJob) => void;
  cancel: (job: PrintJob) => void;
  pin: (job: PrintJob, choice: PrinterChoice | null) => void;
}

function IconAction({
  icon: Icon,
  label,
  className,
  onClick,
}: {
  icon: LucideIcon;
  label: string;
  className: string;
  onClick: () => void;
}) {
  return (
    <WithTooltip content={label}>
      <Button
        aria-label={label}
        title={label}
        variant="ghost"
        size="sm"
        className={cn('h-9 px-3 md:h-7', className)}
        onClick={onClick}
      >
        <Icon className="h-4 w-4" />
      </Button>
    </WithTooltip>
  );
}

/** The moves the server allows on `job` now, as icon buttons. */
export function JobActions({
  job,
  canManage,
  choices,
  on,
}: {
  job: PrintJob;
  canManage: boolean;
  choices: PrinterChoice[];
  on: JobHandlers;
}) {
  const { t } = useTranslation();
  return (
    <div className="flex items-center gap-1 md:justify-end">
      {canManage && (
        <IconAction
          icon={Code2}
          label={t('print.queue.action.viewCode')}
          className="text-muted-foreground hover:text-foreground"
          onClick={() => on.viewCode(job)}
        />
      )}
      {canManage && job.actions.includes('approve') && (
        <IconAction
          icon={CheckCircle2}
          label={t('print.queue.action.approve')}
          className="text-emerald-600 hover:text-emerald-700 dark:text-emerald-400"
          onClick={() => on.approve(job)}
        />
      )}
      {job.actions.includes('reprint') && (
        <IconAction
          icon={RotateCcw}
          label={t('print.queue.action.reprint')}
          className="text-muted-foreground hover:text-foreground"
          onClick={() => on.reprint(job)}
        />
      )}
      {job.actions.includes('cancel') && (
        <IconAction
          icon={Ban}
          label={t('print.queue.action.cancel')}
          className="text-muted-foreground hover:text-red-600 dark:hover:text-red-400"
          onClick={() => on.cancel(job)}
        />
      )}
      {choices.length > 0 && job.actions.includes('pin') && (
        <PrinterSelect
          choices={choices}
          allowAny
          label={t('print.queue.action.pin')}
          className="h-9 w-auto gap-0.5 px-2 md:h-7"
          onPick={(choice) => on.pin(job, choice)}
        >
          <Crosshair className="h-3.5 w-3.5" />
        </PrinterSelect>
      )}
    </div>
  );
}
