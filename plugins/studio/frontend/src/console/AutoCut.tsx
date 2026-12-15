import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, Switch } from '@broccoli/web-sdk/ui';
import { Undo2 } from 'lucide-react';
import { useId } from 'react';

import type { Auto, AutoNote, Why } from '../feed/types.ts';
import { useMomentText } from '../moments/MomentList.tsx';
import { NOTE_SHOWN_MS, OFF_SHOWN_MS } from './auto.ts';

/** Auto-cut's switch, and who drives it. */
export function AutoSwitch({
  auto,
  driving,
  onChange,
}: {
  auto: Auto | undefined;
  driving: boolean;
  onChange: (on: boolean) => void;
}) {
  const { t } = useTranslation();
  const id = useId();
  const driver = auto?.driver ?? null;
  const state =
    driver === null
      ? t('studio.console.auto.off')
      : auto?.paused
        ? t('studio.console.auto.kept')
        : driving
          ? t('studio.console.auto.here')
          : t('studio.console.auto.elsewhere', { name: driver.by });
  return (
    <div className="flex min-w-0 items-center gap-2 rounded-md border px-2 py-1.5 text-sm">
      <Switch
        id={id}
        checked={driver !== null}
        disabled={auto === undefined}
        onCheckedChange={onChange}
        data-testid="auto-cut"
      />
      <label htmlFor={id} className="shrink-0 whitespace-nowrap font-medium">
        {t('studio.console.auto.label')}
      </label>
      <span
        className="ml-auto min-w-0 truncate text-xs text-muted-foreground"
        title={state}
        data-testid="auto-cut-state"
      >
        {state}
      </span>
    </div>
  );
}

/** A reason in the words the moment list uses. */
function useWhyText() {
  const text = useMomentText();
  return (why: Why) =>
    text({
      id: '',
      kind: why.kind,
      weight: 0,
      team:
        why.name !== undefined
          ? { userId: why.team ?? 0, name: why.name }
          : undefined,
      problem: why.problem,
      passes: why.passes,
      tries: why.tries,
      minutes: why.minutes,
      shot: { scene: 'board', params: {} },
    });
}

/** What auto-cut did, and why, in a line. */
export function useNoteText() {
  const { t } = useTranslation();
  const why = useWhyText();
  return (note: AutoNote): string => {
    switch (note.kind) {
      case 'cut':
        return t('studio.console.auto.cut', { why: why(note.why) });
      case 'return':
        return t('studio.console.auto.return');
      case 'off':
        switch (note.reason) {
          case 'turned-off':
            return t('studio.console.auto.offBy', { name: note.by });
          case 'take':
            return t('studio.console.auto.offTake', { name: note.by });
          case 'undo':
            return t('studio.console.auto.offUndo', { name: note.by });
          case 'lapsed':
            return t('studio.console.auto.offLapsed');
          default:
            return note.reason satisfies never;
        }
      default:
        return note satisfies never;
    }
  };
}

/**
 * The line that tells the director what auto-cut just did and why, with
 * Undo and Keep this shot at hand; and, when it stopped, why it stopped.
 */
export function AutoBanner({
  auto,
  nowMs,
  ownOnAir,
  onUndo,
  onKeep,
}: {
  auto: Auto | undefined;
  /** The server's clock. */
  nowMs: number;
  /** Auto-cut's own shot is on air: Undo puts back what it replaced. */
  ownOnAir: boolean;
  onUndo: () => void;
  onKeep: (kept: boolean) => void;
}) {
  const { t } = useTranslation();
  const text = useNoteText();
  const note = auto?.last;
  if (!auto || !note) return null;
  const age = nowMs - note.at_ms;
  const off = note.kind === 'off';
  if (age > (off ? OFF_SHOWN_MS : NOTE_SHOWN_MS)) return null;
  return (
    <div
      className={
        'flex flex-wrap items-center gap-x-3 gap-y-1 rounded-md border px-3 py-1.5 text-sm ' +
        (off
          ? 'border-amber-500/60 text-amber-800 dark:text-amber-300'
          : 'border-sky-500/60')
      }
      role="status"
      data-testid="auto-banner"
      data-kind={note.kind}
    >
      <span className="min-w-0 font-medium">{text(note)}</span>
      <span className="text-xs text-muted-foreground">
        {t('studio.console.auto.ago', {
          seconds: Math.max(0, Math.round(age / 1000)),
        })}
      </span>
      {!off && auto.driver ? (
        <span className="ml-auto flex gap-2">
          {ownOnAir ? (
            <Button
              type="button"
              size="sm"
              variant="outline"
              className="h-7"
              onClick={onUndo}
              data-testid="auto-undo"
            >
              <Undo2 />
              {t('studio.console.undo')}
            </Button>
          ) : null}
          <Button
            type="button"
            size="sm"
            variant={auto.paused ? 'default' : 'outline'}
            className="h-7"
            aria-pressed={auto.paused}
            onClick={() => onKeep(!auto.paused)}
            data-testid="auto-keep"
          >
            {auto.paused
              ? t('studio.console.auto.resume')
              : t('studio.console.auto.keep')}
          </Button>
        </span>
      ) : null}
    </div>
  );
}
