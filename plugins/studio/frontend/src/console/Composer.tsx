import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, Input, Label } from '@broccoli/web-sdk/ui';
import { X } from 'lucide-react';
import { type ReactNode, useId } from 'react';

import type { BoardFeed, BoardRow, Shot } from '../feed/types.ts';
import { BOARD_ROWS } from '../scenes/Board.tsx';
import { firstSolveOf } from '../scenes/Cards.tsx';
import type { Scene } from '../shot.ts';
import type { Presets } from './api.ts';

/** The scenes in the order the console offers them; the digit keys follow it. */
export const CONSOLE_SCENES: readonly Scene[] = [
  'board',
  'team',
  'stats',
  'first-solve',
  'lower-third',
  'paused',
  'hold',
  'blank',
];

/** Scenes that carry the bottom bar, and with it a notice. */
export const WITH_NOTICE: readonly Scene[] = [
  'board',
  'team',
  'stats',
  'first-solve',
  'lower-third',
  'paused',
];

interface Props {
  draft: Shot;
  onChange: (draft: Shot) => void;
  /** The public board: what a broadcast key reads. */
  board: BoardFeed | null;
  /** The desk's presets, once read, and how to save a changed list. */
  presets: Presets | null;
  onSavePresets: (next: Presets) => void;
}

/**
 * Where the director builds the next shot: a scene and what it shows. The
 * shot goes to preview as it is typed; Take puts it on air.
 */
export function Composer({
  draft,
  onChange,
  board,
  presets,
  onSavePresets,
}: Props) {
  const { t } = useTranslation();
  const scene = draft.scene as Scene;
  const params = draft.params;
  const set = (patch: Record<string, unknown>) =>
    onChange({ scene: draft.scene, params: { ...params, ...patch } });
  const choose = (next: Scene) =>
    // A scene's own fields reset; the notice stays with the bar.
    onChange({
      scene: next,
      params:
        WITH_NOTICE.includes(next) && typeof params.notice === 'string'
          ? { notice: params.notice }
          : {},
    });

  return (
    <div className="flex flex-col gap-2">
      <div
        className="grid grid-cols-4 gap-1 xl:grid-cols-8"
        role="radiogroup"
        aria-label={t('studio.console.scene')}
      >
        {CONSOLE_SCENES.map((name, index) => (
          <button
            key={name}
            type="button"
            role="radio"
            aria-checked={scene === name}
            data-scene={name}
            title={t('studio.console.sceneKey', {
              scene: t(`studio.console.scenes.${name}`),
              key: index + 1,
            })}
            onClick={() => choose(name)}
            className={
              'flex items-center justify-between gap-2 rounded-md border px-2 py-1 text-left text-sm transition-colors ' +
              (scene === name
                ? 'border-emerald-600 bg-emerald-600/10'
                : 'hover:bg-accent')
            }
          >
            <span className="truncate">
              {t(`studio.console.scenes.${name}`)}
            </span>
            <kbd className="rounded border px-1 font-mono text-xs text-muted-foreground">
              {index + 1}
            </kbd>
          </button>
        ))}
      </div>

      <div className="grid items-start gap-x-6 gap-y-2 lg:grid-cols-2">
        <div className="min-w-0">
          {scene === 'board' ? (
            <BoardFields params={params} set={set} board={board} />
          ) : null}
          {scene === 'team' ? (
            <TeamFields params={params} set={set} board={board} />
          ) : null}
          {scene === 'stats' ? (
            <Group label={t('studio.console.field.problemMark')}>
              <ProblemPicker
                board={board}
                chosen={
                  typeof params.problem === 'string' ? params.problem : null
                }
                onChoose={(problem) => set({ problem })}
                optional
              />
            </Group>
          ) : null}
          {scene === 'first-solve' ? (
            <FirstSolveFields params={params} set={set} board={board} />
          ) : null}
          {scene === 'lower-third' ? (
            <div className="flex flex-col gap-2">
              <div className="grid gap-3 sm:grid-cols-2">
                <TextField
                  label={t('studio.console.field.name')}
                  value={params.name}
                  max={80}
                  onChange={(name) => set({ name })}
                />
                <TextField
                  label={t('studio.console.field.role')}
                  value={params.role}
                  max={80}
                  onChange={(role) => set({ role })}
                />
              </div>
              <LowerThirdPresets
                params={params}
                set={set}
                presets={presets}
                onSave={onSavePresets}
              />
            </div>
          ) : null}
          {scene === 'paused' ? (
            <div className="grid gap-3 sm:grid-cols-2">
              <TextField
                label={t('studio.console.field.reason')}
                value={params.reason}
                onChange={(reason) => set({ reason })}
              />
              <TextField
                label={t('studio.console.field.note')}
                value={params.note}
                onChange={(note) => set({ note })}
              />
            </div>
          ) : null}
          {scene === 'hold' ? (
            <TextField
              label={t('studio.console.field.holdText')}
              value={params.text}
              placeholder={t('studio.screen.hold.head')}
              onChange={(text) => set({ text })}
            />
          ) : null}
        </div>
        {WITH_NOTICE.includes(scene) ? (
          <NoticeField
            params={params}
            set={set}
            board={board}
            presets={presets}
            onSave={onSavePresets}
          />
        ) : null}
      </div>
    </div>
  );
}

function TextField({
  label,
  value,
  onChange,
  max = 200,
  placeholder,
}: {
  label: string;
  value: unknown;
  onChange: (value: string) => void;
  max?: number;
  placeholder?: string;
}) {
  const id = useId();
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <Label htmlFor={id} className="text-xs">
        {label}
      </Label>
      <Input
        id={id}
        value={typeof value === 'string' ? value : ''}
        maxLength={max}
        placeholder={placeholder}
        onChange={(event) => onChange(event.target.value)}
      />
    </div>
  );
}

type Set = (patch: Record<string, unknown>) => void;

function BoardFields({
  params,
  set,
  board,
}: {
  params: Record<string, unknown>;
  set: Set;
  board: BoardFeed | null;
}) {
  const { t } = useTranslation();
  const rows = board?.rows ?? [];
  const focused =
    typeof params.around === 'number'
      ? rows.find((row) => row.user_id === params.around)
      : undefined;
  const page = typeof params.page === 'number' ? params.page : 0;

  return (
    <Group
      label={
        focused
          ? t('studio.console.field.focusOn')
          : t('studio.console.field.boardPage')
      }
    >
      {focused ? (
        <Chosen
          row={focused}
          clearLabel={t('studio.console.field.focusClear')}
          onClear={() => set({ around: undefined })}
        />
      ) : (
        <>
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="h-8"
            disabled={page === 0}
            onClick={() => set({ page: page - 1 || undefined })}
          >
            {t('studio.console.field.pagePrev')}
          </Button>
          <span className="min-w-14 text-center text-sm tabular-nums">
            {t('studio.console.field.page', { page: page + 1 })}
          </span>
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="h-8"
            disabled={(page + 1) * BOARD_ROWS >= rows.length}
            onClick={() => set({ page: page + 1 })}
          >
            {t('studio.console.field.pageNext')}
          </Button>
          <span className="text-xs text-muted-foreground">
            {t('studio.console.field.focusHint')}
          </span>
        </>
      )}
    </Group>
  );
}

function TeamFields({
  params,
  set,
  board,
}: {
  params: Record<string, unknown>;
  set: Set;
  board: BoardFeed | null;
}) {
  const { t } = useTranslation();
  const rows = board?.rows ?? [];
  const chosen =
    typeof params.team === 'number'
      ? rows.find((row) => row.user_id === params.team)
      : undefined;
  return (
    <Group label={t('studio.console.field.cardOn')}>
      {chosen ? (
        <Chosen
          row={chosen}
          clearLabel={t('studio.console.field.cardClear')}
          onClear={() => set({ team: undefined })}
        />
      ) : (
        <span className="text-sm text-amber-600 dark:text-amber-400">
          {typeof params.team === 'number'
            ? t('studio.console.field.cardGone')
            : t('studio.console.field.cardNone')}
        </span>
      )}
    </Group>
  );
}

/** A labelled row of the composer, its controls on one line under the label. */
function Group({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <span className="text-xs font-medium leading-none">{label}</span>
      <div className="flex min-h-9 min-w-0 flex-wrap items-center gap-2">
        {children}
      </div>
    </div>
  );
}

/** The team a shot is about, and a way to clear it. */
function Chosen({
  row,
  clearLabel,
  onClear,
}: {
  row: BoardRow;
  clearLabel: string;
  onClear: () => void;
}) {
  return (
    <div className="flex min-w-0 items-center gap-2 text-sm">
      <span className="truncate">{row.display_name}</span>
      {row.organization ? (
        <span className="truncate text-muted-foreground">
          {row.organization}
        </span>
      ) : null}
      <Button
        type="button"
        variant="ghost"
        size="icon"
        className="size-7"
        aria-label={clearLabel}
        onClick={onClear}
      >
        <X />
      </Button>
    </div>
  );
}

function FirstSolveFields({
  params,
  set,
  board,
}: {
  params: Record<string, unknown>;
  set: Set;
  board: BoardFeed | null;
}) {
  const { t } = useTranslation();
  const chosen = typeof params.problem === 'string' ? params.problem : null;
  const solve = board && chosen ? firstSolveOf(board, chosen) : null;
  return (
    <div className="flex flex-col gap-2">
      <Group label={t('studio.console.field.problem')}>
        <ProblemPicker
          board={board}
          chosen={chosen}
          onChoose={(problem) => set({ problem })}
        />
      </Group>
      {board && chosen ? (
        <p className="text-sm">
          {solve ? (
            t('studio.console.field.firstSolveBy', {
              team: solve.row.display_name,
            })
          ) : (
            <span className="text-amber-600 dark:text-amber-400">
              {t('studio.console.field.firstSolveNone')}
            </span>
          )}
        </p>
      ) : null}
    </div>
  );
}

/**
 * The board's problems, a dot on each solved on the public board. An
 * `optional` choice clears when it is pressed again.
 */
function ProblemPicker({
  board,
  chosen,
  onChoose,
  optional = false,
}: {
  board: BoardFeed | null;
  chosen: string | null;
  onChoose: (label: string | undefined) => void;
  optional?: boolean;
}) {
  const { t } = useTranslation();
  if (!board || board.problems.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        {t('studio.console.field.noProblems')}
      </p>
    );
  }
  return (
    <div
      className="flex flex-wrap gap-1.5"
      role="radiogroup"
      aria-label={
        optional
          ? t('studio.console.field.problemMark')
          : t('studio.console.field.problem')
      }
    >
      {board.problems.map((problem) => {
        const solved = firstSolveOf(board, problem.label) !== null;
        const on = chosen === problem.label;
        return (
          <button
            key={problem.id}
            type="button"
            role="radio"
            aria-checked={on}
            onClick={() => onChoose(optional && on ? undefined : problem.label)}
            className={
              'min-w-8 rounded-md border px-1.5 py-0.5 text-sm tabular-nums ' +
              (on
                ? 'border-emerald-600 bg-emerald-600/10'
                : solved
                  ? 'hover:bg-accent'
                  : 'text-muted-foreground hover:bg-accent')
            }
          >
            {problem.label}
            {solved ? (
              <span
                className="ml-1 inline-block size-1.5 rounded-full bg-emerald-600 align-middle"
                aria-hidden
              />
            ) : null}
          </button>
        );
      })}
    </div>
  );
}

function NoticeField({
  params,
  set,
  board,
  presets,
  onSave,
}: {
  params: Record<string, unknown>;
  set: Set;
  board: BoardFeed | null;
  presets: Presets | null;
  onSave: (next: Presets) => void;
}) {
  const { t } = useTranslation();
  const problem = typeof params.problem === 'string' ? params.problem : null;
  const solve = board && problem ? firstSolveOf(board, problem) : null;
  const templates = [
    solve
      ? t('studio.console.template.firstSolve', {
          problem: problem ?? '',
          team: solve.row.display_name,
        })
      : null,
    t('studio.console.template.lastHour'),
    t('studio.console.template.frozen'),
  ].filter((text): text is string => text !== null);
  const id = useId();
  const typed = typeof params.notice === 'string' ? params.notice.trim() : '';
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <div className="flex min-w-0 flex-col gap-1">
        <Label htmlFor={id} className="text-xs">
          {t('studio.console.field.notice')}
        </Label>
        <div className="flex min-w-0 gap-1.5">
          <Input
            id={id}
            className="min-w-0 flex-1"
            value={typeof params.notice === 'string' ? params.notice : ''}
            maxLength={200}
            onChange={(event) => set({ notice: event.target.value })}
          />
          {presets && typed && !presets.notices.includes(typed) ? (
            <Button
              type="button"
              variant="outline"
              onClick={() =>
                onSave({ ...presets, notices: [...presets.notices, typed] })
              }
            >
              {t('studio.console.presets.save')}
            </Button>
          ) : null}
        </div>
      </div>
      <div className="flex min-w-0 flex-wrap items-center gap-1.5">
        {templates.map((text) => (
          <Button
            key={text}
            type="button"
            variant="secondary"
            size="sm"
            className="h-8 text-sm font-normal"
            onClick={() => set({ notice: text })}
          >
            {text}
          </Button>
        ))}
        {presets?.notices.map((text) => (
          <Chip
            key={text}
            label={text}
            removeLabel={t('studio.console.presets.remove', { what: text })}
            onPick={() => set({ notice: text })}
            onRemove={() =>
              onSave({
                ...presets,
                notices: presets.notices.filter((n) => n !== text),
              })
            }
          />
        ))}
      </div>
    </div>
  );
}

/** A saved preset: a click uses it, its cross forgets it. */
function Chip({
  label,
  removeLabel,
  onPick,
  onRemove,
}: {
  label: string;
  removeLabel: string;
  onPick: () => void;
  onRemove: () => void;
}) {
  return (
    <span className="inline-flex h-8 max-w-64 items-center rounded-md bg-secondary text-sm">
      <button
        type="button"
        className="min-w-0 truncate py-1 pl-2.5 pr-1 text-left"
        onClick={onPick}
      >
        {label}
      </button>
      <Button
        variant="ghost"
        size="icon"
        className="size-6 text-muted-foreground hover:bg-transparent hover:text-foreground [&_svg]:size-3.5"
        aria-label={removeLabel}
        onClick={onRemove}
      >
        <X />
      </Button>
    </span>
  );
}

/** The saved lower thirds, and a way to save the one typed. */
function LowerThirdPresets({
  params,
  set,
  presets,
  onSave,
}: {
  params: Record<string, unknown>;
  set: Set;
  presets: Presets | null;
  onSave: (next: Presets) => void;
}) {
  const { t } = useTranslation();
  if (!presets) return null;
  const name = typeof params.name === 'string' ? params.name.trim() : '';
  const role = typeof params.role === 'string' ? params.role.trim() : '';
  const saved = presets.lower_thirds.some(
    (third) => third.name === name && third.role === role,
  );
  return (
    <div className="flex flex-wrap items-center gap-1.5">
      {presets.lower_thirds.map((third) => {
        const label = third.role ? `${third.name} · ${third.role}` : third.name;
        return (
          <Chip
            key={label}
            label={label}
            removeLabel={t('studio.console.presets.remove', { what: label })}
            onPick={() => set({ name: third.name, role: third.role })}
            onRemove={() =>
              onSave({
                ...presets,
                lower_thirds: presets.lower_thirds.filter((t3) => t3 !== third),
              })
            }
          />
        );
      })}
      {name && !saved ? (
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="h-8"
          onClick={() =>
            onSave({
              ...presets,
              lower_thirds: [...presets.lower_thirds, { name, role }],
            })
          }
        >
          {t('studio.console.presets.save')}
        </Button>
      ) : presets.lower_thirds.length === 0 ? (
        <span className="text-xs text-muted-foreground">
          {t('studio.console.presets.hint')}
        </span>
      ) : null}
    </div>
  );
}
