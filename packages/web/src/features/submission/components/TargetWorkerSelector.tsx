import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Badge, Button, WithTooltip } from '@broccoli/web-sdk/ui';
import { Pin, X } from 'lucide-react';

import { WorkerPicker } from '@/features/system/components/WorkerPicker';

interface Props {
  selected: string[];
  onChange: (next: string[]) => void;
  disabled?: boolean;
}

/**
 * Admin-only chip multi-select for pinning a submission to specific workers,
 * found by id, host or IP on the server however large the fleet. The parent
 * component is responsible for permission-gating; this component assumes it
 * should render when mounted.
 */
export function TargetWorkerSelector({ selected, onChange, disabled }: Props) {
  const { t } = useTranslation();

  function remove(id: string) {
    onChange(selected.filter((x) => x !== id));
  }

  return (
    <div className="flex flex-wrap items-center gap-2 rounded-md border border-dashed bg-muted/20 px-3 py-2 text-xs">
      <span className="inline-flex items-center gap-1 font-medium text-muted-foreground">
        <Pin className="h-3 w-3" />
        {t('submit.pinTo')}
      </span>

      {selected.length === 0 && (
        <span className="text-muted-foreground">{t('submit.pinToHint')}</span>
      )}

      {selected.map((id) => (
        <Badge
          key={id}
          variant="outline"
          className="gap-1 font-mono text-2xs py-0.5"
        >
          {id}
          <WithTooltip content={t('submit.removeWorker', { id })}>
            <button
              type="button"
              onClick={() => remove(id)}
              disabled={disabled}
              className="ml-0.5 rounded-sm hover:bg-muted/60"
              aria-label={t('submit.removeWorker', { id })}
            >
              <X className="h-3 w-3" />
            </button>
          </WithTooltip>
        </Badge>
      ))}

      <WorkerPicker
        exclude={selected}
        disabled={disabled}
        onPick={(id) => onChange([...selected, id])}
        trigger={
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={disabled}
            className="h-6 px-2 text-2xs"
          >
            {selected.length === 0
              ? t('submit.addWorker')
              : t('submit.addAnother')}
          </Button>
        }
      />
    </div>
  );
}
