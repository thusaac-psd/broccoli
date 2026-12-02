import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Input,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@broccoli/web-sdk/ui';
import { ChevronDown, Search } from 'lucide-react';
import { useState } from 'react';

/** The windows a drill-down looks back over, in minutes. */
export const WINDOWS = [15, 60, 360, 1440] as const;
export type Window = (typeof WINDOWS)[number];

const WINDOW_LABEL = {
  15: 'ops.window.15',
  60: 'ops.window.60',
  360: 'ops.window.360',
  1440: 'ops.window.1440',
} as const;

export function SearchBox({
  value,
  onChange,
}: {
  value: string;
  onChange: (value: string) => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="relative min-w-48 flex-1 sm:max-w-xs">
      <Search
        className="pointer-events-none absolute left-2.5 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground"
        aria-hidden
      />
      <Input
        type="search"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={t('ops.search.contestants')}
        aria-label={t('ops.search.contestants')}
        className="pl-8"
      />
    </div>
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
    <Select
      value={String(value)}
      onValueChange={(v) => onChange(Number(v) as Window)}
    >
      <SelectTrigger
        className="w-auto min-w-36"
        aria-label={t('ops.window.label')}
      >
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {WINDOWS.map((w) => (
          <SelectItem key={w} value={String(w)}>
            {t(WINDOW_LABEL[w])}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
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
          ? 'border-primary bg-primary text-primary-foreground'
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

/**
 * The first `step` of a list that can run long, and a way to show more:
 * a contest day can bring hundreds of rows, and a page that draws them all
 * at once buries the next thing an admin needs.
 */
export function useShowMore<T>(items: readonly T[], step: number) {
  const [limit, setLimit] = useState(step);
  return {
    visible: items.slice(0, limit),
    hidden: Math.max(0, items.length - limit),
    more: () => setLimit((l) => l + step),
    step,
  };
}

export function ShowMore({
  hidden,
  step,
  onClick,
}: {
  hidden: number;
  step: number;
  onClick: () => void;
}) {
  const { t } = useTranslation();
  if (hidden <= 0) return null;
  return (
    <Button variant="ghost" size="sm" className="mt-2 w-full" onClick={onClick}>
      {t('ops.showMore', { count: Math.min(hidden, step), total: hidden })}
      <ChevronDown className="ml-1 h-3.5 w-3.5" aria-hidden />
    </Button>
  );
}

/** Filters a list by what an admin types: any of `fields`, case ignored. */
export function matches(
  query: string,
  ...fields: (string | null | undefined)[]
) {
  const q = query.trim().toLowerCase();
  return q === '' || fields.some((f) => f?.toLowerCase().includes(q));
}
