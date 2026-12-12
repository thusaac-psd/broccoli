import {
  loadedData,
  registryChoiceLabel,
  registryChoices,
  useQueryState,
  useRegistries,
} from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import type { ConfigFieldSlotProps } from '@broccoli/web-sdk/slot';
import { ConfigField, configFieldId } from '@broccoli/web-sdk/slot';
import {
  QueryErrorState,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@broccoli/web-sdk/ui';

export function ManagerLanguageSelector(field: ConfigFieldSlotProps) {
  const { value, onChange, showAsPlaceholder, inheritedValue } = field;
  const { t } = useTranslation();
  const registries = useQueryState(useRegistries());
  const languages = loadedData(registries)?.languages;
  const isLoading = registries.status === 'loading';

  const selectedValue = showAsPlaceholder
    ? ''
    : typeof value === 'string'
      ? value
      : '';
  const inheritedDisplay =
    showAsPlaceholder && typeof inheritedValue === 'string'
      ? inheritedValue
      : undefined;

  // A stored language this server does not register stays chosen, shown as
  // unavailable.
  const choices = registryChoices(
    languages?.map((lang) => lang.id),
    selectedValue,
  );
  const nameOf = (id: string) =>
    languages?.find((lang) => lang.id === id)?.name ?? id;

  return (
    <ConfigField field={field}>
      <Select
        value={selectedValue}
        onValueChange={(v) => onChange(v)}
        disabled={languages === undefined}
      >
        <SelectTrigger id={configFieldId(field.path)} className="w-full">
          <SelectValue
            placeholder={
              inheritedDisplay
                ? inheritedDisplay
                : isLoading
                  ? t('admin.loading')
                  : t('admin.submissionFormat.language')
            }
          />
        </SelectTrigger>
        <SelectContent>
          {choices.map((choice) => (
            <SelectItem key={choice.value} value={choice.value}>
              {registryChoiceLabel(choice, nameOf(choice.value), t)}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      {registries.status === 'error' && (
        <QueryErrorState state={registries} className="py-4" />
      )}
    </ConfigField>
  );
}
