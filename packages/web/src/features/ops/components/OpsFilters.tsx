import { useTranslation } from '@broccoli/web-sdk/i18n';
import { FilterDropdown, SearchInput } from '@broccoli/web-sdk/ui';
import { Clock } from 'lucide-react';

/** The windows a drill-down looks back over, in minutes. */
export const WINDOWS = [15, 60, 360, 1440] as const;
export const DEFAULT_WINDOW: Window = 15;
export type Window = (typeof WINDOWS)[number];

/** The window the URL names, or the default one. */
export function parseWindow(raw: string | null): Window {
  return WINDOWS.find((w) => String(w) === raw) ?? DEFAULT_WINDOW;
}

const WINDOW_LABEL = {
  15: 'ops.window.15',
  60: 'ops.window.60',
  360: 'ops.window.360',
  1440: 'ops.window.1440',
} as const;

/** The panels' search box, sized like every list's search. */
export function SearchBox({
  value,
  onChange,
  label,
}: {
  label?: string;
  value: string;
  onChange: (value: string) => void;
}) {
  const { t } = useTranslation();
  return (
    <SearchInput
      type="search"
      value={value}
      onChange={onChange}
      placeholder={label ?? t('ops.search.contestants')}
      className="min-w-48 flex-1 sm:max-w-sm sm:flex-initial sm:basis-64"
    />
  );
}

export function WindowSelect({
  value,
  onChange,
}: {
  value: Window;
  onChange: (value: Window) => void;
}) {
  const { t } = useTranslation();
  return (
    <FilterDropdown
      icon={<Clock className="h-4 w-4" />}
      value={String(value)}
      options={WINDOWS.map((w) => ({
        value: String(w),
        label: t(WINDOW_LABEL[w]),
      }))}
      onChange={(v) => onChange(Number(v) as Window)}
    />
  );
}

/** A filter that reads as what it counts: a label and its figure, pressed
 * while it filters. */
export function Chip({
  pressed,
  onClick,
  label,
  figure,
}: {
  pressed: boolean;
  onClick: () => void;
  label: string;
  figure?: string;
}) {
  return (
    <button
      type="button"
      aria-pressed={pressed}
      onClick={onClick}
      className={`inline-flex items-center gap-1.5 rounded-full border px-3 py-1 text-xs font-medium transition-colors focus-visible:outline-hidden focus-visible:ring-2 focus-visible:ring-ring ${
        pressed
          ? 'border-primary bg-primary-solid text-primary-solid-foreground'
          : 'bg-card hover:bg-muted'
      }`}
    >
      {label}
      {figure !== undefined && (
        <span
          className={`tabular-nums ${pressed ? 'opacity-90' : 'text-muted-foreground'}`}
        >
          {figure}
        </span>
      )}
    </button>
  );
}
