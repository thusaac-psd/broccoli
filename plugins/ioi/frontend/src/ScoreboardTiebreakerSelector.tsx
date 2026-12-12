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

import type { ScoreboardTiebreaker } from './types';

const TIEBREAKER_OPTIONS: ReadonlyArray<{
  value: ScoreboardTiebreaker;
  labelKey: string;
  descriptionKey: string;
}> = [
  {
    value: 'equal_rank',
    labelKey: 'ioi.scoreboardTiebreaker.equalRank.label',
    descriptionKey: 'ioi.scoreboardTiebreaker.equalRank.description',
  },
  {
    value: 'sum_score_time',
    labelKey: 'ioi.scoreboardTiebreaker.sumScoreTime.label',
    descriptionKey: 'ioi.scoreboardTiebreaker.sumScoreTime.description',
  },
  {
    value: 'max_score_time',
    labelKey: 'ioi.scoreboardTiebreaker.maxScoreTime.label',
    descriptionKey: 'ioi.scoreboardTiebreaker.maxScoreTime.description',
  },
];

function isScoreboardTiebreaker(value: unknown): value is ScoreboardTiebreaker {
  return (
    value === 'equal_rank' ||
    value === 'sum_score_time' ||
    value === 'max_score_time'
  );
}

export function ScoreboardTiebreakerSelector(field: ConfigFieldSlotProps) {
  const { value, onChange, showAsPlaceholder, inheritedValue } = field;
  const { t } = useTranslation();
  // The value in effect, which the hint explains: the one set here, else
  // the inherited one, else the default.
  const effective =
    !showAsPlaceholder && isScoreboardTiebreaker(value)
      ? value
      : isScoreboardTiebreaker(inheritedValue)
        ? inheritedValue
        : 'equal_rank';
  const hintKey = TIEBREAKER_OPTIONS.find(
    (option) => option.value === effective,
  )?.descriptionKey;

  return (
    <ConfigField
      field={field}
      description={t('ioi.scoreboardTiebreaker.description')}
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
          {TIEBREAKER_OPTIONS.map((option) => (
            <SelectItem key={option.value} value={option.value}>
              {t(option.labelKey)}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </ConfigField>
  );
}
