import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, FilterDropdown, Input, Label } from '@broccoli/web-sdk/ui';
import { AlertOctagon, ListFilter, X } from 'lucide-react';

import type { DlqFilterState } from '@/features/dlq/filter';
import type { DlqResolvedFilter } from '@/features/dlq/types';
import { messageTypeMeta } from '@/features/dlq/utils/messageType';

const RESOLVED_OPTIONS: DlqResolvedFilter[] = ['unresolved', 'all', 'resolved'];
const MESSAGE_TYPES = [
  'stuck_submission',
  'stuck_submission_judgement',
  'stuck_code_run',
  'operation_task',
  'hook_event',
];
const ALL = 'all';

/**
 * The DLQ list's filters: open or resolved, the kind of message, its error
 * code (those the open messages have), the contest and problem of its
 * submission, and when it last failed.
 */
export function DlqFilterBar({
  value,
  errorCodes,
  onChange,
}: {
  value: DlqFilterState;
  /** The error codes to offer: those the open messages have now. */
  errorCodes: readonly string[];
  onChange: (next: DlqFilterState) => void;
}) {
  const { t } = useTranslation();
  const set = (patch: Partial<DlqFilterState>) =>
    onChange({ ...value, ...patch });
  const codes =
    value.errorCode && !errorCodes.includes(value.errorCode)
      ? [...errorCodes, value.errorCode]
      : errorCodes;
  const filtered =
    value.type ||
    value.errorCode ||
    value.contestId ||
    value.problemId ||
    value.since ||
    value.until ||
    value.resolved !== 'unresolved';

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        <div className="flex gap-1 rounded-md border bg-muted/30 p-0.5 text-xs">
          {RESOLVED_OPTIONS.map((opt) => (
            <button
              key={opt}
              type="button"
              onClick={() => set({ resolved: opt })}
              className={`rounded px-3 py-1 transition-colors ${
                value.resolved === opt
                  ? 'bg-background font-medium text-foreground shadow-sm'
                  : 'text-muted-foreground hover:text-foreground'
              }`}
            >
              {t(`dlq.filter.${opt}`)}
            </button>
          ))}
        </div>
        <FilterDropdown
          icon={<ListFilter className="h-4 w-4" />}
          value={value.type || ALL}
          options={[
            { value: ALL, label: t('dlq.filter.allTypes') },
            ...MESSAGE_TYPES.map((type) => {
              const key = messageTypeMeta(type).labelKey;
              return { value: type, label: key ? t(key) : type };
            }),
          ]}
          onChange={(next) => set({ type: next === ALL ? '' : next })}
        />
        <FilterDropdown
          icon={<AlertOctagon className="h-4 w-4" />}
          value={value.errorCode || ALL}
          options={[
            { value: ALL, label: t('dlq.filter.allErrors') },
            ...codes.map((code) => ({ value: code, label: code })),
          ]}
          onChange={(next) => set({ errorCode: next === ALL ? '' : next })}
        />
        {filtered && (
          <Button
            variant="ghost"
            size="sm"
            className="h-9"
            onClick={() =>
              onChange({
                type: '',
                resolved: 'unresolved',
                errorCode: '',
                contestId: '',
                problemId: '',
                since: '',
                until: '',
              })
            }
          >
            <X className="mr-1 h-4 w-4" />
            {t('dlq.filter.clear')}
          </Button>
        )}
      </div>
      <div className="grid gap-2 sm:grid-cols-4">
        <div className="space-y-1">
          <Label htmlFor="dlq-contest" className="text-xs">
            {t('dlq.filter.contestId')}
          </Label>
          <Input
            id="dlq-contest"
            inputMode="numeric"
            className="h-9"
            value={value.contestId}
            onChange={(e) => set({ contestId: e.target.value.trim() })}
          />
        </div>
        <div className="space-y-1">
          <Label htmlFor="dlq-problem" className="text-xs">
            {t('dlq.filter.problemId')}
          </Label>
          <Input
            id="dlq-problem"
            inputMode="numeric"
            className="h-9"
            value={value.problemId}
            onChange={(e) => set({ problemId: e.target.value.trim() })}
          />
        </div>
        <div className="space-y-1">
          <Label htmlFor="dlq-since" className="text-xs">
            {t('dlq.filter.since')}
          </Label>
          <Input
            id="dlq-since"
            type="datetime-local"
            className="h-9"
            value={value.since}
            onChange={(e) => set({ since: e.target.value })}
          />
        </div>
        <div className="space-y-1">
          <Label htmlFor="dlq-until" className="text-xs">
            {t('dlq.filter.until')}
          </Label>
          <Input
            id="dlq-until"
            type="datetime-local"
            className="h-9"
            value={value.until}
            onChange={(e) => set({ until: e.target.value })}
          />
        </div>
      </div>
    </div>
  );
}
