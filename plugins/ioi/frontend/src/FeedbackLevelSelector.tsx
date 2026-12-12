import { useTranslation } from '@broccoli/web-sdk/i18n';
import type { ConfigFieldSlotProps } from '@broccoli/web-sdk/slot';
import { ConfigField, configFieldId } from '@broccoli/web-sdk/slot';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@broccoli/web-sdk/ui';

import { getConfiguredTokenMode } from './config-rules';
import type { FeedbackLevel } from './types';

const FEEDBACK_OPTIONS: ReadonlyArray<{
  value: FeedbackLevel;
  labelKey: string;
}> = [
  { value: 'full', labelKey: 'ioi.contestInfo.feedback.full' },
  {
    value: 'subtask_scores',
    labelKey: 'ioi.contestInfo.feedback.subtaskScores',
  },
  { value: 'total_only', labelKey: 'ioi.contestInfo.feedback.totalOnly' },
  { value: 'none', labelKey: 'ioi.contestInfo.feedback.none' },
];

export function FeedbackLevelSelector(field: ConfigFieldSlotProps) {
  const { value, onChange, formValues, showAsPlaceholder } = field;
  const { t } = useTranslation();
  const tokenMode = getConfiguredTokenMode(formValues);
  const tokenEnabled = tokenMode !== 'none';
  const selectedValue = showAsPlaceholder
    ? undefined
    : typeof value === 'string' &&
        FEEDBACK_OPTIONS.some((option) => option.value === value)
      ? value
      : 'full';
  return (
    <ConfigField
      field={field}
      hint={
        tokenEnabled
          ? t('ioi.feedbackLevel.tokenEnabledHint')
          : t('ioi.feedbackLevel.tokenDisabledHint')
      }
    >
      <Select value={selectedValue ?? ''} onValueChange={(v) => onChange(v)}>
        <SelectTrigger id={configFieldId(field.path)} className="w-full">
          <SelectValue placeholder={field.unsetText} />
        </SelectTrigger>
        <SelectContent>
          {FEEDBACK_OPTIONS.map((option) => (
            <SelectItem key={option.value} value={option.value}>
              {t(option.labelKey)}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </ConfigField>
  );
}
