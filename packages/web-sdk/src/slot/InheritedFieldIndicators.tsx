/**
 * Shared UI components for displaying config field inheritance state.
 */
import { useTranslation } from '@/i18n';

/** Badge showing the source scope of an inherited value (e.g., "Contest"). */
export function InheritedBadge({ source }: { source: string }) {
  return (
    <span className="inline-flex shrink-0 items-center rounded-full bg-primary/10 px-2 py-px text-xs font-normal leading-5 text-primary">
      {source}
    </span>
  );
}

/**
 * Annotation below a field showing inheritance info.
 * When `isOverride` is true: "Overrides {value} from {source}"
 * When false: "from {source}"
 */
export function InheritedAnnotation({
  source,
  value,
  isOverride,
}: {
  source: string;
  value: string;
  isOverride: boolean;
}) {
  const { t } = useTranslation();
  if (isOverride) {
    return (
      <p className="mt-1 text-xs text-muted-foreground">
        {t('plugins.config.overridesAnnotation', { value, source })}
      </p>
    );
  }
  return (
    <p className="mt-1 text-xs text-primary">
      {t('plugins.config.inheritedFromAnnotation', { source })}
    </p>
  );
}
