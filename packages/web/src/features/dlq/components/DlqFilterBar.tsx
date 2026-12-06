import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  DateTimePicker,
  FilterBar,
  FilterDropdown,
  Label,
} from '@broccoli/web-sdk/ui';
import { AlertOctagon, ListFilter } from 'lucide-react';

import { ContestPicker, ProblemPicker } from '@/components/RecordPickers';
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

/** A filter's local date and time (`YYYY-MM-DDTHH:mm`) as a date. */
function fromLocal(text: string): Date | undefined {
  if (!text) return undefined;
  const date = new Date(text);
  return Number.isNaN(date.getTime()) ? undefined : date;
}

/** A date as the filter keeps it: local `YYYY-MM-DDTHH:mm`, or empty. */
function toLocal(date: Date | undefined): string {
  if (!date) return '';
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

function idOf(text: string): number | null {
  return /^\d+$/.test(text) ? Number(text) : null;
}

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
      <FilterBar
        active={Boolean(filtered)}
        onClear={() =>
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
        <ContestPicker
          value={idOf(value.contestId)}
          onChange={(id) =>
            set({
              contestId: id === null ? '' : String(id),
              // A problem picked by its label in one contest means nothing in another.
              problemId: id === idOf(value.contestId) ? value.problemId : '',
            })
          }
          className="w-full sm:w-60"
        />
        <ProblemPicker
          value={idOf(value.problemId)}
          contestId={idOf(value.contestId)}
          onChange={(id) => set({ problemId: id === null ? '' : String(id) })}
          className="w-full sm:w-60"
        />
      </FilterBar>
      <div className="grid max-w-xl gap-3 sm:grid-cols-2">
        <div className="grid gap-1.5">
          <Label htmlFor="dlq-since" className="text-xs text-muted-foreground">
            {t('dlq.filter.since')}
          </Label>
          <DateTimePicker
            id="dlq-since"
            value={fromLocal(value.since)}
            onChange={(d) => set({ since: toLocal(d) })}
          />
        </div>
        <div className="grid gap-1.5">
          <Label htmlFor="dlq-until" className="text-xs text-muted-foreground">
            {t('dlq.filter.until')}
          </Label>
          <DateTimePicker
            id="dlq-until"
            value={fromLocal(value.until)}
            onChange={(d) => set({ until: toLocal(d) })}
          />
        </div>
      </div>
    </div>
  );
}
