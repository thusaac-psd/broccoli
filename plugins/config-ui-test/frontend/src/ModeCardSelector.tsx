/**
 * Replaces the `mode` dropdown with a visual card selector.
 * Each mode gets a card with an icon, name, and description.
 *
 * Receives slot props: { value, label, description, schema, onChange, showAsPlaceholder, inheritedValue, inheritedSource, ... }
 */

import { useTranslation } from '@broccoli/web-sdk/i18n';
import type { ConfigFieldSlotProps } from '@broccoli/web-sdk/slot';
import { ConfigField, configFieldId } from '@broccoli/web-sdk/slot';
import { ChoiceCards } from '@broccoli/web-sdk/ui';

/** Icon glyph and description translation key for each known mode. */
const MODE_INFO: Record<string, { icon: string; descriptionKey: string }> = {
  fast: {
    icon: '\u26A1',
    descriptionKey: 'config-ui-test.modeCard.fast.description',
  },
  balanced: {
    icon: '\u2696\uFE0F',
    descriptionKey: 'config-ui-test.modeCard.balanced.description',
  },
  thorough: {
    icon: '\uD83D\uDD0D',
    descriptionKey: 'config-ui-test.modeCard.thorough.description',
  },
  experimental: {
    icon: '\uD83E\uDDEA',
    descriptionKey: 'config-ui-test.modeCard.experimental.description',
  },
};

/** Glyph shown for a mode the plugin has no card info for. */
const UNKNOWN_MODE_ICON = '\u2753';

export function ModeCardSelector(field: ConfigFieldSlotProps) {
  const { value, schema, onChange, showAsPlaceholder, inheritedValue } = field;
  const { t } = useTranslation();
  // `schema.enum` is `unknown[] | undefined` in the shared slot type (JSON
  // schema enum values are arbitrary in general); this field is always a
  // list of mode-name strings in practice, so narrow it defensively rather
  // than trusting the schema's declared type or casting past it.
  const modes = (schema.enum ?? Object.keys(MODE_INFO)).filter(
    (mode): mode is string => typeof mode === 'string',
  );
  const selected =
    !showAsPlaceholder && typeof value === 'string' ? value : undefined;
  const unset =
    typeof inheritedValue === 'string'
      ? inheritedValue
      : typeof schema.default === 'string'
        ? schema.default
        : undefined;

  return (
    <ConfigField
      field={field}
      layout="stacked"
      asGroup
      hint={t('config-ui-test.pluginOverrideBadge')}
    >
      <ChoiceCards
        aria-labelledby={`${configFieldId(field.path)}-label`}
        columns={2}
        options={modes.map((mode) => {
          const info = MODE_INFO[mode];
          return {
            value: mode,
            title: <span className="capitalize">{mode}</span>,
            description: info ? t(info.descriptionKey) : undefined,
            tag: info?.icon ?? UNKNOWN_MODE_ICON,
          };
        })}
        value={selected}
        unsetValue={unset}
        onChange={onChange}
      />
    </ConfigField>
  );
}
