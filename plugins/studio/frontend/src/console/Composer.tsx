import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, Input, Label } from '@broccoli/web-sdk/ui';
import { X } from 'lucide-react';
import { type ReactNode, type RefObject, useId, useState } from 'react';

import type { BoardFeed, BoardRow, Shot } from '../feed/types.ts';
import { BOARD_ROWS } from '../scenes/Board.tsx';
import { firstSolveOf } from '../scenes/Cards.tsx';
import type { Scene } from '../shot.ts';
import { findTeams } from './model.ts';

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
const WITH_NOTICE: readonly Scene[] = [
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
  searchRef: RefObject<HTMLInputElement | null>;
}

/**
 * Where the director builds the next shot: a scene and what it shows. The
 * shot goes to preview as it is typed; Take puts it on air.
 */
export function Composer({ draft, onChange, board, searchRef }: Props) {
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
    <div className="flex flex-col gap-3">
      <div
        className="grid grid-cols-3 gap-1.5 sm:grid-cols-6"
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
            onClick={() => choose(name)}
            className={
              'flex items-center justify-between gap-2 rounded-md border px-2.5 py-2 text-left text-sm transition-colors ' +
              (scene === name
                ? 'border-emerald-600 bg-emerald-600/10 font-semibold'
                : 'hover:bg-accent')
            }
          >
            <span className="truncate">
              {t(`studio.console.scenes.${name}`)}
            </span>
            <kbd className="rounded border px-1 font-mono text-2xs text-muted-foreground">
              {index + 1}
            </kbd>
          </button>
        ))}
      </div>

      {scene === 'board' ? (
        <BoardFields
          params={params}
          set={set}
          board={board}
          searchRef={searchRef}
        />
      ) : null}
      {scene === 'team' ? (
        <TeamFields
          params={params}
          set={set}
          board={board}
          searchRef={searchRef}
        />
      ) : null}
      {scene === 'stats' ? (
        <ProblemPicker
          board={board}
          chosen={typeof params.problem === 'string' ? params.problem : null}
          onChoose={(problem) => set({ problem })}
          optional
        />
      ) : null}
      {scene === 'first-solve' ? (
        <FirstSolveFields params={params} set={set} board={board} />
      ) : null}
      {scene === 'lower-third' ? (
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

      {WITH_NOTICE.includes(scene) ? (
        <NoticeField params={params} set={set} board={board} />
      ) : null}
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
  searchRef,
}: {
  params: Record<string, unknown>;
  set: Set;
  board: BoardFeed | null;
  searchRef: RefObject<HTMLInputElement | null>;
}) {
  const { t } = useTranslation();
  const rows = board?.rows ?? [];
  const focused =
    typeof params.around === 'number'
      ? rows.find((row) => row.user_id === params.around)
      : undefined;
  const page = typeof params.page === 'number' ? params.page : 0;

  return (
    <TeamSearch
      label={t('studio.console.field.team')}
      rows={rows}
      searchRef={searchRef}
      onPick={(row) => set({ around: row.user_id, page: undefined })}
      chosen={focused}
      chosenLabel={t('studio.console.field.focusOn')}
      clearLabel={t('studio.console.field.focusClear')}
      onClear={() => set({ around: undefined })}
    >
      <div className="flex items-center gap-1">
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={focused !== undefined || page === 0}
          onClick={() => set({ page: page - 1 || undefined })}
        >
          {t('studio.console.field.pagePrev')}
        </Button>
        <span className="min-w-16 text-center text-sm tabular-nums">
          {focused
            ? t('studio.console.field.pageFocused')
            : t('studio.console.field.page', { page: page + 1 })}
        </span>
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={
            focused !== undefined || (page + 1) * BOARD_ROWS >= rows.length
          }
          onClick={() => set({ page: page + 1 })}
        >
          {t('studio.console.field.pageNext')}
        </Button>
      </div>
    </TeamSearch>
  );
}

function TeamFields({
  params,
  set,
  board,
  searchRef,
}: {
  params: Record<string, unknown>;
  set: Set;
  board: BoardFeed | null;
  searchRef: RefObject<HTMLInputElement | null>;
}) {
  const { t } = useTranslation();
  const rows = board?.rows ?? [];
  const chosen =
    typeof params.team === 'number'
      ? rows.find((row) => row.user_id === params.team)
      : undefined;
  return (
    <div className="flex flex-col gap-2">
      <TeamSearch
        label={t('studio.console.field.cardTeam')}
        rows={rows}
        searchRef={searchRef}
        onPick={(row) => set({ team: row.user_id })}
        chosen={chosen}
        chosenLabel={t('studio.console.field.cardOn')}
        clearLabel={t('studio.console.field.cardClear')}
        onClear={() => set({ team: undefined })}
      />
      {chosen === undefined ? (
        <p className="text-sm text-amber-600 dark:text-amber-400">
          {typeof params.team === 'number'
            ? t('studio.console.field.cardGone')
            : t('studio.console.field.cardNone')}
        </p>
      ) : null}
    </div>
  );
}

/**
 * Finds a team on the public board by name, school, username or member,
 * and shows the one chosen.
 */
function TeamSearch({
  label,
  rows,
  searchRef,
  onPick,
  chosen,
  chosenLabel,
  clearLabel,
  onClear,
  children,
}: {
  label: string;
  rows: BoardRow[];
  searchRef: RefObject<HTMLInputElement | null>;
  onPick: (row: BoardRow) => void;
  chosen: BoardRow | undefined;
  chosenLabel: string;
  clearLabel: string;
  onClear: () => void;
  children?: ReactNode;
}) {
  const { t } = useTranslation();
  const [query, setQuery] = useState('');
  const id = useId();
  const found = findTeams(rows, query);
  const pick = (row: BoardRow) => {
    onPick(row);
    setQuery('');
  };

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-end gap-3">
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <Label htmlFor={id} className="text-xs">
            {label}
            <kbd className="ml-1.5 rounded border px-1 font-mono text-2xs text-muted-foreground">
              /
            </kbd>
          </Label>
          <Input
            id={id}
            ref={searchRef}
            value={query}
            placeholder={t('studio.console.field.teamHint')}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Enter' && found[0]) pick(found[0]);
              if (event.key === 'Escape') setQuery('');
            }}
          />
        </div>
        {children}
      </div>
      {found.length > 0 ? (
        <ul
          className="divide-y rounded-md border"
          aria-label={t('studio.console.field.teamResults')}
        >
          {found.map((row) => (
            <li key={row.user_id}>
              <button
                type="button"
                className="flex w-full items-center gap-3 px-3 py-1.5 text-left text-sm hover:bg-accent"
                onClick={() => pick(row)}
              >
                <span className="w-8 shrink-0 text-right tabular-nums text-muted-foreground">
                  {row.rank ?? '–'}
                </span>
                <span className="truncate font-medium">{row.display_name}</span>
                <span className="truncate text-xs text-muted-foreground">
                  {row.organization ?? row.username}
                </span>
              </button>
            </li>
          ))}
        </ul>
      ) : null}
      {chosen ? (
        <div className="flex items-center gap-2 text-sm">
          <span className="text-muted-foreground">{chosenLabel}</span>
          <span className="font-medium">{chosen.display_name}</span>
          {chosen.organization ? (
            <span className="truncate text-muted-foreground">
              {chosen.organization}
            </span>
          ) : null}
          <Button
            type="button"
            variant="ghost"
            size="icon"
            aria-label={clearLabel}
            onClick={onClear}
          >
            <X />
          </Button>
        </div>
      ) : null}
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
      <ProblemPicker
        board={board}
        chosen={chosen}
        onChoose={(problem) => set({ problem })}
      />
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
              'min-w-9 rounded-md border px-2 py-1 text-sm font-semibold tabular-nums ' +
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
}: {
  params: Record<string, unknown>;
  set: Set;
  board: BoardFeed | null;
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
  return (
    <div className="flex flex-col gap-1.5">
      <TextField
        label={t('studio.console.field.notice')}
        value={params.notice}
        onChange={(notice) => set({ notice })}
      />
      <div className="flex flex-wrap gap-1.5">
        {templates.map((text) => (
          <Button
            key={text}
            type="button"
            variant="secondary"
            size="sm"
            onClick={() => set({ notice: text })}
          >
            {text}
          </Button>
        ))}
      </div>
    </div>
  );
}
