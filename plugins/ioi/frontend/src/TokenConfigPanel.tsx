/**
 * Replaces the `tokens` group with a token mode picker that shows only the
 * fields the chosen mode reads.
 */
import { useTranslation } from '@broccoli/web-sdk/i18n';
import type { ConfigFieldSlotProps } from '@broccoli/web-sdk/slot';
import {
  ConfigFieldGroup,
  configFieldId,
  ConfigFieldIndicator,
  ConfigFieldRow,
} from '@broccoli/web-sdk/slot';
import { ChoiceCards, NumberInput } from '@broccoli/web-sdk/ui';

import { getConfiguredScoringMode } from './config-rules';

interface TokenValue {
  mode?: string;
  initial?: number;
  max?: number;
  regen_interval_min?: number;
}

const TOKEN_MODES = [
  {
    key: 'none',
    labelKey: 'ioi.tokenConfig.mode.none.label',
    descKey: 'ioi.tokenConfig.mode.none.desc',
  },
  {
    key: 'fixed_budget',
    labelKey: 'ioi.tokenConfig.mode.fixedBudget.label',
    descKey: 'ioi.tokenConfig.mode.fixedBudget.desc',
  },
  {
    key: 'regenerating',
    labelKey: 'ioi.tokenConfig.mode.regenerating.label',
    descKey: 'ioi.tokenConfig.mode.regenerating.desc',
  },
] as const;

type TokenMode = (typeof TOKEN_MODES)[number]['key'];

function isTokenMode(value: unknown): value is TokenMode {
  return TOKEN_MODES.some((mode) => mode.key === value);
}

export function TokenConfigPanel(field: ConfigFieldSlotProps) {
  const { value, onChange, formValues, path } = field;
  const { t } = useTranslation();
  const val: TokenValue = (
    typeof value === 'object' && value !== null ? value : {}
  ) as TokenValue;
  const scoringMode = getConfiguredScoringMode(formValues);
  const tokensRequired = scoringMode === 'best_tokened_or_last';
  const mode = isTokenMode(val.mode) ? val.mode : 'none';
  const initial = val.initial ?? 2;
  const max = val.max ?? 5;
  const id = (key: string) => configFieldId([...path, key]);

  const update = (patch: Partial<TokenValue>) => {
    onChange({ ...val, ...patch });
  };

  const hint = (text: string) => (
    <p className="text-xs leading-relaxed text-muted-foreground">{text}</p>
  );

  return (
    <ConfigFieldGroup
      label={field.label}
      description={field.description}
      indicator={
        <ConfigFieldIndicator
          field={{
            isExplicitValue: field.hasExplicitDescendant,
            isDirty: field.isDirty,
            inheritedSource: field.inheritedSource,
          }}
        />
      }
    >
      <div className="divide-y rounded-lg border bg-card">
        <ConfigFieldRow
          fieldId={id('mode')}
          label={t('ioi.tokenConfig.mode.title')}
          layout="stacked"
          asGroup
        >
          <ChoiceCards
            aria-labelledby={`${id('mode')}-label`}
            options={TOKEN_MODES.map((m) => ({
              value: m.key,
              title: t(m.labelKey),
              description: t(m.descKey),
              disabled: tokensRequired && m.key === 'none',
            }))}
            value={mode}
            onChange={(next) => update({ mode: next })}
          />
          {tokensRequired && hint(t('ioi.tokenConfig.requiredForScoringMode'))}
          {hint(
            mode === 'none'
              ? t('ioi.tokenConfig.disabledMessage')
              : t('ioi.tokenConfig.feedbackNote'),
          )}
        </ConfigFieldRow>

        {mode !== 'none' && (
          <ConfigFieldRow
            fieldId={id('initial')}
            label={t('ioi.tokenConfig.initialTokens')}
            description={
              mode === 'fixed_budget'
                ? t('ioi.tokenConfig.fixedDuration')
                : t('ioi.tokenConfig.startingTokens')
            }
            layout="inline"
          >
            <NumberInput
              id={id('initial')}
              integer
              min={0}
              max={100}
              value={initial}
              onChange={(v) => update({ initial: v ?? 0 })}
            />
          </ConfigFieldRow>
        )}

        {mode === 'regenerating' && (
          <>
            <ConfigFieldRow
              fieldId={id('max')}
              label={t('ioi.tokenConfig.maximum')}
              description={t('ioi.tokenConfig.cap')}
              layout="inline"
            >
              <NumberInput
                id={id('max')}
                integer
                min={0}
                max={100}
                value={max}
                onChange={(v) => update({ max: v ?? 0 })}
              />
            </ConfigFieldRow>
            <ConfigFieldRow
              fieldId={id('regen_interval_min')}
              label={t('ioi.tokenConfig.interval')}
              description={t('ioi.tokenConfig.minutesPerToken')}
              layout="inline"
            >
              <NumberInput
                id={id('regen_interval_min')}
                integer
                min={1}
                max={1440}
                value={val.regen_interval_min ?? 30}
                onChange={(v) => update({ regen_interval_min: v ?? 1 })}
              />
            </ConfigFieldRow>
          </>
        )}
      </div>
    </ConfigFieldGroup>
  );
}
