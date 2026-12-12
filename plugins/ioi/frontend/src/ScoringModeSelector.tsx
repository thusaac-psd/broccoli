/**
 * Replaces the `scoring_mode` dropdown with one card per scoring mode: the
 * IOI years that used it, its formula and what it means.
 */
import { useTranslation } from '@broccoli/web-sdk/i18n';
import type { ConfigFieldSlotProps } from '@broccoli/web-sdk/slot';
import { ConfigField, configFieldId } from '@broccoli/web-sdk/slot';
import { ChoiceCards } from '@broccoli/web-sdk/ui';

import { getConfiguredTokenMode } from './config-rules';

const MODES = [
  {
    key: 'best_tokened_or_last',
    titleKey: 'ioi.scoringMode.bestTokenedOrLast.title',
    eraKey: 'ioi.scoringMode.bestTokenedOrLast.era',
    formula: 'max(tokened, last)',
    descriptionKey: 'ioi.scoringMode.bestTokenedOrLast.description',
  },
  {
    key: 'max_submission',
    titleKey: 'ioi.scoringMode.maxSubmission.title',
    eraKey: 'ioi.scoringMode.maxSubmission.era',
    formula: 'max(s\u2081 \u2026 s\u2099)',
    descriptionKey: 'ioi.scoringMode.maxSubmission.description',
  },
  {
    key: 'sum_best_subtask',
    titleKey: 'ioi.scoringMode.sumBestSubtask.title',
    eraKey: 'ioi.scoringMode.sumBestSubtask.era',
    formula: '\u03A3 max(st\u1d62)',
    descriptionKey: 'ioi.scoringMode.sumBestSubtask.description',
  },
] as const;

type ScoringMode = (typeof MODES)[number]['key'];

function isScoringMode(value: unknown): value is ScoringMode {
  return MODES.some((mode) => mode.key === value);
}

export function ScoringModeSelector(field: ConfigFieldSlotProps) {
  const {
    value,
    onChange,
    formValues,
    setFieldValue,
    showAsPlaceholder,
    inheritedValue,
    schema,
  } = field;
  const { t } = useTranslation();
  const tokenMode = getConfiguredTokenMode(formValues);
  // The mode in effect while none is set here: the inherited one, else the
  // default.
  const unset = isScoringMode(inheritedValue)
    ? inheritedValue
    : isScoringMode(schema.default)
      ? schema.default
      : undefined;

  const handleSelect = (mode: ScoringMode) => {
    onChange(mode);

    if (
      mode === 'best_tokened_or_last' &&
      tokenMode === 'none' &&
      setFieldValue
    ) {
      setFieldValue(['tokens', 'mode'], 'fixed_budget');
    }
  };

  return (
    <ConfigField
      field={field}
      layout="stacked"
      asGroup
      hint={
        <details>
          <summary className="cursor-pointer">
            {t('ioi.scoringMode.howItWorks')}
          </summary>
          <span className="mt-1 block">{t('ioi.scoringMode.explanation')}</span>
        </details>
      }
    >
      <ChoiceCards
        aria-labelledby={`${configFieldId(field.path)}-label`}
        options={MODES.map((mode) => ({
          value: mode.key,
          title: t(mode.titleKey),
          description: t(mode.descriptionKey),
          tag: mode.formula,
          note: t(mode.eraKey),
        }))}
        value={!showAsPlaceholder && isScoringMode(value) ? value : undefined}
        unsetValue={unset}
        onChange={handleSelect}
      />
    </ConfigField>
  );
}
