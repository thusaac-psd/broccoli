/**
 * Replaces the plain text input for `accent_color` with a native color picker
 * plus a text input showing the hex value, and a live preview swatch.
 *
 * Receives slot props: { value, label, description, schema, onChange, showAsPlaceholder, inheritedValue, inheritedSource, ... }
 */

import { useTranslation } from '@broccoli/web-sdk/i18n';
import type { ConfigFieldSlotProps } from '@broccoli/web-sdk/slot';
import { ConfigField, configFieldId } from '@broccoli/web-sdk/slot';
import { Input } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';

export function ColorPickerField(field: ConfigFieldSlotProps) {
  const { value, label, onChange, showAsPlaceholder, inheritedValue } = field;
  const { t } = useTranslation();
  const displayColor = showAsPlaceholder
    ? typeof inheritedValue === 'string'
      ? inheritedValue
      : '#000000'
    : typeof value === 'string'
      ? value
      : '#000000';

  return (
    <ConfigField field={field} hint={t('config-ui-test.pluginOverrideBadge')}>
      <div className="flex items-center gap-3">
        {/* Native color picker */}
        <input
          aria-label={label}
          type="color"
          value={displayColor}
          onChange={(e) => onChange(e.target.value)}
          className={cn(
            'h-9 w-12 cursor-pointer rounded-md border border-input p-0.5',
            showAsPlaceholder && 'opacity-40',
          )}
        />
        {/* Hex text input */}
        <Input
          id={configFieldId(field.path)}
          type="text"
          value={showAsPlaceholder ? '' : displayColor}
          placeholder={
            showAsPlaceholder && inheritedValue
              ? String(inheritedValue)
              : undefined
          }
          onChange={(e) => onChange(e.target.value)}
          maxLength={20}
          className="min-w-0 flex-1 font-mono"
        />
        {/* Live preview swatch */}
        <div className="flex items-center gap-2">
          <div
            className={cn(
              'h-9 w-9 rounded-md border border-input',
              showAsPlaceholder && 'opacity-40',
            )}
            style={{ backgroundColor: displayColor }}
          />
          <span className="text-xs text-muted-foreground">
            {t('config-ui-test.colorPicker.preview')}
          </span>
        </div>
      </div>
    </ConfigField>
  );
}
