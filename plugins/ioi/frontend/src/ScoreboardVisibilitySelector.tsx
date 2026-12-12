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

import type { ScoreboardVisibility } from './types';

const VISIBILITY_OPTIONS: ReadonlyArray<{
  value: ScoreboardVisibility;
  labelKey: string;
  descriptionKey: string;
}> = [
  {
    value: 'admins_only',
    labelKey: 'ioi.scoreboardVisibility.adminsOnly.label',
    descriptionKey: 'ioi.scoreboardVisibility.adminsOnly.description',
  },
  {
    value: 'all_contest_viewers',
    labelKey: 'ioi.scoreboardVisibility.allContestViewers.label',
    descriptionKey: 'ioi.scoreboardVisibility.allContestViewers.description',
  },
];

function isScoreboardVisibility(value: unknown): value is ScoreboardVisibility {
  return value === 'admins_only' || value === 'all_contest_viewers';
}

export function ScoreboardVisibilitySelector(field: ConfigFieldSlotProps) {
  const { value, onChange, showAsPlaceholder, inheritedValue } = field;
  const { t } = useTranslation();
  // The value in effect, which the hint explains: the one set here, else
  // the inherited one, else the default.
  const effective =
    !showAsPlaceholder && isScoreboardVisibility(value)
      ? value
      : isScoreboardVisibility(inheritedValue)
        ? inheritedValue
        : 'admins_only';
  const hintKey = VISIBILITY_OPTIONS.find(
    (option) => option.value === effective,
  )?.descriptionKey;

  return (
    <ConfigField
      field={field}
      description={t('ioi.scoreboardVisibility.description')}
      hint={hintKey ? t(hintKey) : undefined}
    >
      <Select
        value={showAsPlaceholder ? '' : effective}
        onValueChange={(v) => onChange(v)}
      >
        <SelectTrigger id={configFieldId(field.path)} className="w-full">
          <SelectValue placeholder={field.unsetText} />
        </SelectTrigger>
        <SelectContent>
          {VISIBILITY_OPTIONS.map((option) => (
            <SelectItem key={option.value} value={option.value}>
              {t(option.labelKey)}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </ConfigField>
  );
}
