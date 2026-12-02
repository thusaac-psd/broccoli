import { useErrorMessage } from '@broccoli/web-sdk/api';
import { unsettledMessageKey } from '@broccoli/web-sdk/hooks';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Input,
  Label,
  Popover,
  PopoverContent,
  PopoverTrigger,
  Switch,
  toast,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { useQueryClient } from '@tanstack/react-query';
import { AlertTriangle, Check, Printer, Sparkles, Users } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';

import { balloonKeys, useBalloonsApi } from '../lib/api';
import { colorClashes } from '../lib/board';
import { isLight, PALETTE, paletteKey } from '../lib/palette';
import type { Board, Problem } from '../types';
import { BalloonDot, useColorName } from './BalloonChip';

interface Props {
  board: Board;
}

/**
 * What organizers set up before the contest, on the page runners use: whether
 * the contest uses balloons, the hold window, each problem's color, and who
 * still has no seat.
 */
export function SetupPanel({ board }: Props) {
  return (
    <div className="flex flex-col gap-6">
      <SettingsSection board={board} />
      <ColorsSection board={board} />
      <SeatsSection board={board} />
    </div>
  );
}

function Section({
  title,
  description,
  children,
  id,
}: {
  title: string;
  description?: string;
  children: React.ReactNode;
  id: string;
}) {
  return (
    <section
      aria-labelledby={id}
      className="flex flex-col gap-4 rounded-xl border bg-card p-4 md:p-5"
    >
      <div>
        <h2 id={id} className="text-base font-semibold">
          {title}
        </h2>
        {description && (
          <p className="mt-1 text-sm text-muted-foreground">{description}</p>
        )}
      </div>
      {children}
    </section>
  );
}

function SettingsSection({ board }: Props) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const api = useBalloonsApi(board.contest.id);
  const queryClient = useQueryClient();
  const [enabled, setEnabled] = useState(board.settings.enabled);
  const [hold, setHold] = useState(String(board.settings.hold_last_minutes));
  const [saving, setSaving] = useState(false);
  const holdMinutes = Number(hold);
  const holdValid =
    hold.trim() !== '' &&
    Number.isInteger(holdMinutes) &&
    holdMinutes >= 0 &&
    holdMinutes <= 600;
  const dirty =
    enabled !== board.settings.enabled ||
    holdMinutes !== board.settings.hold_last_minutes;

  const save = async () => {
    setSaving(true);
    try {
      await api.saveSettings({ enabled, hold_last_minutes: holdMinutes });
      toast.success(t('balloons.setup.saved'));
      await queryClient.invalidateQueries({
        queryKey: balloonKeys.board(board.contest.id),
      });
      void queryClient.invalidateQueries({
        queryKey: balloonKeys.summary(board.contest.id),
      });
    } catch (error) {
      toast.error(errorMessage(error, t('balloons.setup.saveFailed')));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Section id="balloons-settings" title={t('balloons.setup.settingsTitle')}>
      <div className="flex items-start justify-between gap-4">
        <div>
          <Label htmlFor="balloons-enabled" className="text-sm font-medium">
            {t('balloons.setup.enabled')}
          </Label>
          <p className="text-sm text-muted-foreground">
            {t('balloons.setup.enabledHint')}
          </p>
        </div>
        <Switch
          id="balloons-enabled"
          checked={enabled}
          onCheckedChange={setEnabled}
        />
      </div>
      <div className="flex flex-col gap-1.5">
        <Label htmlFor="balloons-hold" className="text-sm font-medium">
          {t('balloons.setup.hold')}
        </Label>
        <div className="flex items-center gap-2">
          <Input
            id="balloons-hold"
            type="number"
            inputMode="numeric"
            min={0}
            max={600}
            className="w-24"
            value={hold}
            onChange={(e) => setHold(e.target.value)}
            aria-invalid={!holdValid}
          />
          <span className="text-sm text-muted-foreground">
            {t('balloons.setup.minutes')}
          </span>
        </div>
        <p className="text-sm text-muted-foreground">
          {holdValid && holdMinutes > 0
            ? t('balloons.setup.holdOn', { minutes: String(holdMinutes) })
            : t('balloons.setup.holdOff')}
        </p>
      </div>
      <div>
        <Button
          onClick={() => void save()}
          disabled={!dirty || !holdValid || saving}
        >
          {t('balloons.setup.save')}
        </Button>
      </div>
    </Section>
  );
}

function ColorsSection({ board }: Props) {
  const { t } = useTranslation();
  const format = useFormat();
  const errorMessage = useErrorMessage();
  const api = useBalloonsApi(board.contest.id);
  const queryClient = useQueryClient();
  const colorName = useColorName();
  const [draft, setDraft] = useState<Problem[]>(board.problems);
  const [saving, setSaving] = useState(false);

  const dirty = draft.some((p) => {
    const saved = board.problems.find((s) => s.problem_id === p.problem_id);
    return (
      (saved?.color ?? null) !== (p.color ?? null) ||
      (saved?.color_name ?? '') !== (p.color_name ?? '')
    );
  });
  const clashes = colorClashes(draft);
  const missing = draft.filter((p) => !p.color);

  const update = (problemId: number, patch: Partial<Problem>) =>
    setDraft((list) =>
      list.map((p) => (p.problem_id === problemId ? { ...p, ...patch } : p)),
    );

  /** Gives every problem without a color one no other problem has. */
  const autofill = () =>
    setDraft((list) => {
      const used = new Set(list.map((p) => p.color?.toLowerCase()));
      const free = PALETTE.map((c) => c.hex).filter((hex) => !used.has(hex));
      return list.map((p) =>
        p.color ? p : { ...p, color: free.shift() ?? null, color_name: null },
      );
    });

  const save = async () => {
    setSaving(true);
    try {
      const result = await api.setColors(
        draft
          .filter((p): p is Problem & { color: string } => p.color !== null)
          .map((p) => ({
            problem_id: p.problem_id,
            color: p.color,
            color_name: p.color_name ?? '',
          })),
      );
      if (!result.settled) {
        toast.error(t(unsettledMessageKey(result.outcome)));
        return;
      }
      toast.success(t('balloons.setup.colorsSaved'));
      await queryClient.invalidateQueries({
        queryKey: balloonKeys.board(board.contest.id),
      });
    } catch (error) {
      toast.error(errorMessage(error, t('balloons.setup.saveFailed')));
    } finally {
      setSaving(false);
    }
  };

  const printSheet = () => {
    const sheet = window.open('', '_blank');
    if (!sheet) {
      toast.error(t('balloons.setup.popupBlocked'));
      return;
    }
    const doc = sheet.document;
    doc.title = t('balloons.sheet.title', { contest: board.contest.title });
    const style = doc.createElement('style');
    style.textContent =
      'body{font-family:system-ui,sans-serif;margin:24px;color:#111}' +
      'h1{font-size:20px;margin:0 0 16px}' +
      'table{border-collapse:collapse;width:100%}' +
      'td{border-bottom:1px solid #ddd;padding:10px 8px;font-size:18px}' +
      '.dot{width:44px;height:44px;border-radius:50%;border:1px solid #999;' +
      'display:flex;align-items:center;justify-content:center;font-weight:700;' +
      'print-color-adjust:exact;-webkit-print-color-adjust:exact}';
    doc.head.append(style);
    const heading = doc.createElement('h1');
    heading.textContent = doc.title;
    const table = doc.createElement('table');
    for (const problem of draft) {
      const tr = table.insertRow();
      const dotCell = tr.insertCell();
      const dot = doc.createElement('div');
      dot.className = 'dot';
      dot.textContent = problem.label;
      if (problem.color) {
        dot.style.background = problem.color;
        dot.style.color = isLight(problem.color) ? '#111' : '#fff';
      }
      dotCell.append(dot);
      tr.insertCell().textContent =
        colorName(problem) ?? t('balloons.card.noColor');
      tr.insertCell().textContent = `${problem.label}. ${problem.title}`;
    }
    doc.body.append(heading, table);
    sheet.focus();
    sheet.print();
  };

  return (
    <Section
      id="balloons-colors"
      title={t('balloons.setup.colorsTitle')}
      description={t('balloons.setup.colorsHint')}
    >
      <ul className="flex flex-col divide-y rounded-lg border">
        {draft.map((problem) => (
          <li
            key={problem.problem_id}
            className="flex flex-wrap items-center gap-3 px-3 py-2.5"
          >
            <ColorPicker
              problem={problem}
              onPick={(color) =>
                update(problem.problem_id, { color, color_name: null })
              }
            />
            <div className="min-w-0 flex-1 basis-40">
              <p className="truncate text-sm font-medium">
                {problem.label}. {problem.title}
              </p>
            </div>
            <Input
              className="h-9 w-40"
              value={problem.color_name ?? ''}
              placeholder={colorName({ ...problem, color_name: null }) ?? ''}
              aria-label={t('balloons.setup.colorName', {
                label: problem.label,
              })}
              maxLength={24}
              disabled={!problem.color}
              onChange={(e) =>
                update(problem.problem_id, { color_name: e.target.value })
              }
            />
          </li>
        ))}
      </ul>
      {clashes.length > 0 && (
        <p className="flex items-start gap-2 text-sm text-amber-800 dark:text-amber-300">
          <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden />
          {t('balloons.setup.clash', {
            groups: format.list(
              clashes.map((group) => format.list(group.map((p) => p.label))),
            ),
          })}
        </p>
      )}
      <div className="flex flex-wrap gap-2">
        <Button onClick={() => void save()} disabled={!dirty || saving}>
          {t('balloons.setup.saveColors')}
        </Button>
        {missing.length > 0 && (
          <Button variant="outline" onClick={autofill}>
            <Sparkles className="mr-1.5 h-4 w-4" aria-hidden />
            {t('balloons.setup.autofill', { count: missing.length })}
          </Button>
        )}
        <Button variant="outline" onClick={printSheet}>
          <Printer className="mr-1.5 h-4 w-4" aria-hidden />
          {t('balloons.setup.printSheet')}
        </Button>
      </div>
    </Section>
  );
}

function ColorPicker({
  problem,
  onPick,
}: {
  problem: Problem;
  onPick: (color: string | null) => void;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const pick = (color: string | null) => {
    onPick(color);
    setOpen(false);
  };
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <button
          type="button"
          className="rounded-full focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          aria-label={t('balloons.setup.pickColor', { label: problem.label })}
        >
          <BalloonDot problem={problem} />
        </button>
      </PopoverTrigger>
      <PopoverContent className="w-64" align="start">
        <div className="grid grid-cols-5 gap-2">
          {PALETTE.map((c) => {
            const selected = problem.color?.toLowerCase() === c.hex;
            return (
              <button
                key={c.hex}
                type="button"
                title={t(c.key)}
                aria-label={t(c.key)}
                aria-pressed={selected}
                onClick={() => pick(c.hex)}
                className={cn(
                  'flex h-9 w-9 items-center justify-center rounded-full border',
                  isLight(c.hex)
                    ? 'border-foreground/25'
                    : 'border-transparent',
                  selected && 'ring-2 ring-primary ring-offset-2',
                )}
                style={{ backgroundColor: c.hex }}
              >
                {selected && (
                  <Check
                    className={cn(
                      'h-4 w-4',
                      isLight(c.hex) ? 'text-neutral-900' : 'text-white',
                    )}
                    aria-hidden
                  />
                )}
              </button>
            );
          })}
        </div>
        <div className="mt-3 flex items-center justify-between gap-2 border-t pt-3">
          <label className="flex items-center gap-2 text-sm">
            <input
              type="color"
              className="h-8 w-10 cursor-pointer rounded border bg-transparent"
              value={problem.color ?? '#888888'}
              onChange={(e) => onPick(e.target.value)}
            />
            {t('balloons.setup.customColor')}
          </label>
          {problem.color && (
            <Button size="sm" variant="ghost" onClick={() => pick(null)}>
              {t('balloons.setup.noColor')}
            </Button>
          )}
        </div>
        {problem.color && !paletteKey(problem.color) && (
          <p className="mt-2 text-xs text-muted-foreground">
            {t('balloons.setup.customHint')}
          </p>
        )}
      </PopoverContent>
    </Popover>
  );
}

function SeatsSection({ board }: Props) {
  const { t } = useTranslation();
  const seated = board.participant_count - board.unseated_count;
  return (
    <Section
      id="balloons-seats"
      title={t('balloons.setup.seatsTitle')}
      description={t('balloons.setup.seatsHint')}
    >
      <p className="text-sm">
        {t('balloons.setup.seated', {
          seated: String(seated),
          total: String(board.participant_count),
        })}
      </p>
      {board.unseated.length > 0 && (
        <ul className="flex flex-wrap gap-1.5">
          {board.unseated.map((team) => (
            <li
              key={team.username}
              className="rounded-md bg-muted px-2 py-0.5 text-xs"
            >
              {team.display_name}
            </li>
          ))}
          {board.unseated_count > board.unseated.length && (
            <li className="px-1 text-xs text-muted-foreground">
              {t('balloons.setup.andMore', {
                count: board.unseated_count - board.unseated.length,
              })}
            </li>
          )}
        </ul>
      )}
      <div>
        <Button asChild variant="outline">
          <Link to={`/contests/${board.contest.id}?manage=seats`}>
            <Users className="mr-1.5 h-4 w-4" aria-hidden />
            {t('balloons.setup.openParticipants')}
          </Link>
        </Button>
      </div>
    </Section>
  );
}
