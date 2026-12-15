import { useTranslation } from '@broccoli/web-sdk/i18n';
import { WithTooltip } from '@broccoli/web-sdk/ui';
import { GripVertical } from 'lucide-react';

import type { Gap, useReorder } from './reorder.ts';

/** The handle a row is dragged by to reorder its list. */
export function Grip({
  id,
  grip,
}: {
  id: string;
  grip: ReturnType<typeof useReorder>['grip'];
}) {
  const { t } = useTranslation();
  return (
    <WithTooltip content={t('studio.slates.editor.reorder')}>
      <span
        role="button"
        tabIndex={-1}
        aria-label={t('studio.slates.editor.reorder')}
        data-grip={id}
        className="flex size-6 shrink-0 cursor-grab touch-none items-center justify-center text-muted-foreground active:cursor-grabbing [&_svg]:size-3.5"
        {...grip(id)}
      >
        <GripVertical />
      </span>
    </WithTooltip>
  );
}

/** Where a dragged row would land, drawn on row `index` of `count`. */
export function DropMark({
  gap,
  id,
  index,
  count,
}: {
  gap: Gap | null;
  id: string;
  index: number;
  count: number;
}) {
  if (!gap || gap.id === id) return null;
  const above = gap.at === index;
  const below = index === count - 1 && gap.at === count;
  if (!above && !below) return null;
  return (
    <span
      aria-hidden
      className={
        above
          ? 'absolute inset-x-0 -top-px h-0.5 bg-sky-500'
          : 'absolute inset-x-0 -bottom-px h-0.5 bg-sky-500'
      }
    />
  );
}
