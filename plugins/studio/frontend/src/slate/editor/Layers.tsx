import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { ArrowDown, ArrowUp, Eye, EyeOff, Lock, LockOpen } from 'lucide-react';
import type { ReactNode } from 'react';

import type { Block, Slate } from '../model.ts';
import { DropMark, Grip } from './Grip.tsx';
import * as ops from './ops.ts';
import { useReorder } from './reorder.ts';

/** The slate's blocks, top first: pick, lock, hide and restack them. */
export function Layers({
  slate,
  selected,
  onSelect,
  onChange,
}: {
  slate: Slate;
  selected: ReadonlySet<string>;
  onSelect: (ids: string[], toggle: boolean) => void;
  onChange: (slate: Slate) => void;
}) {
  const { t } = useTranslation();
  const blocks = [...slate.blocks].reverse();
  const ids = blocks.map((b) => b.id);
  // The list shows the drawing order top first.
  const { gap, grip } = useReorder(ids, (id, to) =>
    onChange(ops.moveTo(slate, id, blocks.length - 1 - to)),
  );
  return (
    <section className="flex flex-col gap-2" aria-labelledby="slate-layers">
      <h3 id="slate-layers" className="text-sm font-semibold">
        {t('studio.slates.editor.layers')}
      </h3>
      {blocks.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {t('studio.slates.editor.empty')}
        </p>
      ) : (
        <ul className="divide-y rounded-md border" data-testid="slate-layers">
          {blocks.map((b, i) => (
            <li
              key={b.id}
              className={cn(
                'relative flex items-center gap-1 px-2 py-0.5 text-sm',
                selected.has(b.id) && 'bg-sky-600/10',
                gap?.id === b.id && 'opacity-60',
              )}
              data-layer={b.id}
              data-row
            >
              <DropMark gap={gap} id={b.id} index={i} count={blocks.length} />
              <Grip id={b.id} grip={grip} />
              <button
                type="button"
                className="min-w-0 flex-1 truncate text-left"
                onClick={(event) =>
                  onSelect(
                    [b.id],
                    event.shiftKey || event.ctrlKey || event.metaKey,
                  )
                }
              >
                <span
                  className={cn(
                    b.hidden && 'text-muted-foreground line-through',
                  )}
                >
                  {layerName(b, t)}
                </span>
              </button>
              <IconToggle
                label={t(
                  b.hidden
                    ? 'studio.slates.editor.show'
                    : 'studio.slates.editor.hide',
                )}
                onClick={() =>
                  onChange(
                    ops.flag(slate, new Set([b.id]), 'hidden', !b.hidden),
                  )
                }
              >
                {b.hidden ? <EyeOff /> : <Eye />}
              </IconToggle>
              <IconToggle
                label={t(
                  b.locked
                    ? 'studio.slates.editor.unlock'
                    : 'studio.slates.editor.lock',
                )}
                onClick={() =>
                  onChange(
                    ops.flag(slate, new Set([b.id]), 'locked', !b.locked),
                  )
                }
              >
                {b.locked ? <Lock /> : <LockOpen />}
              </IconToggle>
              <IconToggle
                label={t('studio.slates.editor.forward')}
                disabled={i === 0}
                onClick={() => onChange(ops.restack(slate, b.id, 1))}
              >
                <ArrowUp />
              </IconToggle>
              <IconToggle
                label={t('studio.slates.editor.backward')}
                disabled={i === blocks.length - 1}
                onClick={() => onChange(ops.restack(slate, b.id, -1))}
              >
                <ArrowDown />
              </IconToggle>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function IconToggle({
  label,
  onClick,
  disabled = false,
  children,
}: {
  label: string;
  onClick: () => void;
  disabled?: boolean;
  children: ReactNode;
}) {
  return (
    <Button
      type="button"
      variant="ghost"
      size="icon"
      className="size-6 [&_svg]:size-3.5"
      title={label}
      aria-label={label}
      disabled={disabled}
      onClick={onClick}
    >
      {children}
    </Button>
  );
}

/** A layer's name: a text block's own words, else its kind. */
function layerName(b: Block, t: (key: string) => string): string {
  if (b.kind === 'text') return b.props.text.split('\n')[0]!.slice(0, 40);
  return t(`studio.slates.editor.kinds.${b.kind}`);
}
