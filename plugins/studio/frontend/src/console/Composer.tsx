import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, Input, Label, useShowMore } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { ChevronRight, X } from 'lucide-react';
import { type ReactNode, useId } from 'react';
import { Link } from 'react-router';

import { LIMITS } from '../contract.gen.ts';
import type { BoardFeed, BoardRow, Shot } from '../feed/types.ts';
import { firstSolveOf } from '../scenes/Cards.tsx';
import type { Scene } from '../shot.ts';
import type { SlateSummary } from '../slate/model.ts';
import type { SlateData } from '../slate/SlateCanvas.tsx';
import type { SlateSource } from '../slate/SlateScene.tsx';
import { SlateThumb } from '../slate/SlateThumb.tsx';
import { aroundTeams, readTeams, SPLIT_MAX, topTeams } from '../split.ts';
import type { LowerThirdPreset, Presets, PresetsEdit } from './api.ts';

/** Saves `edit` to the desk's presets. For one that forgets a preset,
    `forgot` names it and brings it back. */
export type SavePresets = (
  edit: PresetsEdit,
  forgot?: { what: string; back: PresetsEdit },
) => void;

/** The scenes in the order the console offers them; the digit keys follow it. */
export const CONSOLE_SCENES: readonly Scene[] = [
  'board',
  'team',
  'split',
  'stats',
  'first-solve',
  'lower-third',
  'paused',
  'hold',
  'blank',
  'ceremony',
  'slate',
];

/** How many scenes the digit keys reach. */
const KEYED = 9;

/** Scenes that carry the bottom bar, and with it a notice. */
export const WITH_NOTICE: readonly Scene[] = [
  'board',
  'team',
  'split',
  'stats',
  'first-solve',
  'lower-third',
  'paused',
  'ceremony',
];

interface Props {
  /** The scenes offered, in `CONSOLE_SCENES` order. */
  scenes: readonly Scene[];
  draft: Shot;
  onChange: (draft: Shot) => void;
  /** The public board: what a broadcast key reads. */
  board: BoardFeed | null;
  /** The desk's presets, once read, and how to save a change to it. */
  presets: Presets | null;
  onSavePresets: SavePresets;
  /** Team feeds play: a relay is set. */
  hasFeeds?: boolean;
  /** Opens the slate cards, which live beside the composer. */
  onOpenSlates?: () => void;
}

/**
 * Where the director builds the next shot: a scene and what it shows. The
 * shot goes to preview as it is typed; Take puts it on air.
 */
export function Composer({
  scenes,
  draft,
  onChange,
  board,
  presets,
  onSavePresets,
  hasFeeds = false,
  onOpenSlates,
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
  // The board has fields only while it is centred on a team on it.
  const alone =
    scene === 'board' &&
    !board?.rows.some((row) => row.user_id === params.around);

  return (
    <div className="flex flex-col gap-2">
      <div
        className="grid grid-cols-3 gap-1"
        role="radiogroup"
        aria-label={t('studio.console.scene')}
      >
        {scenes.map((name, index) =>
          name === 'slate' ? (
            // Not a scene of its own: it opens the cards, each a slate.
            <button
              key={name}
              type="button"
              aria-pressed={scene === 'slate'}
              data-testid="open-slates"
              onClick={onOpenSlates}
              className={
                'flex items-center justify-between gap-1 rounded-md border px-1.5 py-1 text-left text-sm transition-colors ' +
                (scene === 'slate'
                  ? 'border-emerald-600 bg-emerald-600/10'
                  : 'hover:bg-accent')
              }
            >
              <span className="truncate">{t('studio.slates.title')}</span>
              <ChevronRight
                className="size-3.5 shrink-0 text-muted-foreground"
                aria-hidden
              />
            </button>
          ) : (
            <button
              key={name}
              type="button"
              role="radio"
              aria-checked={scene === name}
              data-scene={name}
              title={
                index < KEYED
                  ? t('studio.console.sceneKey', {
                      scene: t(`studio.console.scenes.${name}`),
                      key: index + 1,
                    })
                  : t(`studio.console.scenes.${name}`)
              }
              onClick={() => choose(name)}
              className={
                'flex items-center justify-between gap-1 rounded-md border px-1.5 py-1 text-left text-sm transition-colors ' +
                (scene === name
                  ? 'border-emerald-600 bg-emerald-600/10'
                  : 'hover:bg-accent')
              }
            >
              <span className="truncate">
                {t(`studio.console.scenes.${name}`)}
              </span>
              {index < KEYED ? (
                <kbd className="rounded border px-1 font-mono text-xs text-muted-foreground">
                  {t('studio.console.sceneKbd', { key: index + 1 })}
                </kbd>
              ) : null}
            </button>
          ),
        )}
      </div>

      <div className="flex flex-col gap-2">
        <div className={cn('min-w-0', alone && 'hidden')}>
          {scene === 'board' ? (
            <BoardFields params={params} set={set} board={board} />
          ) : null}
          {scene === 'team' ? (
            <TeamFields
              params={params}
              set={set}
              board={board}
              hasFeeds={hasFeeds}
            />
          ) : null}
          {scene === 'split' ? (
            <SplitFields
              params={params}
              set={set}
              board={board}
              hasFeeds={hasFeeds}
            />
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
                  max={LIMITS.PRESET_LINE_MAX}
                  onChange={(name) => set({ name })}
                />
                <TextField
                  label={t('studio.console.field.role')}
                  value={params.role}
                  max={LIMITS.PRESET_LINE_MAX}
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

  // The board pages from the foot of the standings; here it shows only the
  // team it is centred on.
  if (!focused) return null;
  return (
    <Group label={t('studio.console.field.focusOn')}>
      <Chosen
        row={focused}
        clearLabel={t('studio.console.field.focusClear')}
        onClear={() => set({ around: undefined })}
      />
    </Group>
  );
}

function TeamFields({
  params,
  set,
  board,
  hasFeeds,
}: {
  params: Record<string, unknown>;
  set: Set;
  board: BoardFeed | null;
  hasFeeds: boolean;
}) {
  const { t } = useTranslation();
  const rows = board?.rows ?? [];
  const chosen =
    typeof params.team === 'number'
      ? rows.find((row) => row.user_id === params.team)
      : undefined;
  const cam = params.view === 'cam';
  return (
    <div className="flex flex-col gap-2">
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
      {hasFeeds ? (
        <Group label={t('studio.console.view.label')}>
          <div
            className="flex gap-1"
            role="radiogroup"
            aria-label={t('studio.console.view.label')}
          >
            {VIEWS.map((view) => (
              <button
                key={view}
                type="button"
                role="radio"
                aria-checked={(view === 'cam') === cam}
                className={cn(
                  'rounded-md border px-2 py-1 text-sm',
                  (view === 'cam') === cam
                    ? 'border-emerald-600 bg-emerald-600/10'
                    : 'hover:bg-accent',
                )}
                onClick={() =>
                  set({ view: view === 'cam' ? 'cam' : undefined })
                }
              >
                {t(`studio.console.view.${view}`)}
              </button>
            ))}
          </div>
        </Group>
      ) : null}
    </div>
  );
}

function SplitFields({
  params,
  set,
  board,
  hasFeeds,
}: {
  params: Record<string, unknown>;
  set: Set;
  board: BoardFeed | null;
  hasFeeds: boolean;
}) {
  const { t } = useTranslation();
  const rows = new Map((board?.rows ?? []).map((row) => [row.user_id, row]));
  const teams = readTeams(params.teams);
  const rotate =
    params.rotate === 4 || params.rotate === 8 ? params.rotate : null;
  const first = teams[0] !== undefined ? rows.get(teams[0]) : undefined;
  const choose = (next: number[]) => set({ teams: next, rotate: undefined });
  return (
    <div className="flex flex-col gap-2">
      {hasFeeds ? <SplitView params={params} set={set} /> : null}
      <Group label={t('studio.console.split.choose')}>
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() => choose(topTeams(board, 4))}
        >
          {t('studio.console.split.top', { count: 4 })}
        </Button>
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() => choose(topTeams(board, 8))}
        >
          {t('studio.console.split.top', { count: 8 })}
        </Button>
        {first ? (
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() =>
              choose(
                aroundTeams(board, first.user_id, teams.length > 4 ? 8 : 4),
              )
            }
          >
            {t('studio.console.split.around', { team: first.display_name })}
          </Button>
        ) : null}
        {([4, 8] as const).map((size) => (
          <Button
            key={size}
            type="button"
            variant="outline"
            size="sm"
            aria-pressed={rotate === size}
            className={cn(
              rotate === size && 'border-emerald-600 bg-emerald-600/10',
            )}
            onClick={() =>
              set({
                rotate: rotate === size ? undefined : size,
                teams: undefined,
              })
            }
          >
            {t('studio.console.split.rotate', { count: size })}
          </Button>
        ))}
      </Group>
      <Group
        label={t('studio.console.split.teams', {
          count: teams.length,
          max: SPLIT_MAX,
        })}
      >
        {rotate ? (
          <span className="text-sm text-muted-foreground">
            {t('studio.console.split.rotating', { count: rotate })}
          </span>
        ) : teams.length === 0 ? (
          <span className="text-sm text-muted-foreground">
            {t('studio.console.split.pick')}
          </span>
        ) : (
          <ul
            className="flex min-w-0 flex-wrap gap-1"
            aria-label={t('studio.console.split.chosen')}
          >
            {teams.map((id) => {
              const row = rows.get(id);
              return (
                <li key={id}>
                  <button
                    type="button"
                    className="flex max-w-56 items-center gap-1 rounded border px-2 py-0.5 text-sm hover:bg-accent"
                    aria-label={t('studio.console.split.remove', {
                      team: row?.display_name ?? String(id),
                    })}
                    onClick={() =>
                      choose(teams.filter((other) => other !== id))
                    }
                  >
                    <span className="truncate">
                      {row ? row.display_name : t('studio.console.split.gone')}
                    </span>
                    <X className="size-3.5 shrink-0" aria-hidden />
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </Group>
    </div>
  );
}

/** What the team focus scene's big slot plays. */
const VIEWS = ['screen', 'cam'] as const;

/** What each split slot plays: the screen, the screen with the webcam in
    its corner, or the webcam. */
const SPLIT_VIEWS = ['screen', 'both', 'cam'] as const;

function SplitView({
  params,
  set,
}: {
  params: Record<string, unknown>;
  set: Set;
}) {
  const { t } = useTranslation();
  const current =
    params.view === 'cam' || params.view === 'both' ? params.view : 'screen';
  return (
    <Group label={t('studio.console.split.viewLabel')}>
      <div
        className="flex gap-1"
        role="radiogroup"
        aria-label={t('studio.console.split.viewLabel')}
      >
        {SPLIT_VIEWS.map((view) => (
          <button
            key={view}
            type="button"
            role="radio"
            aria-checked={view === current}
            className={cn(
              'whitespace-nowrap rounded-md border px-2 py-1 text-sm',
              view === current
                ? 'border-emerald-600 bg-emerald-600/10'
                : 'hover:bg-accent',
            )}
            onClick={() => set({ view: view === 'screen' ? undefined : view })}
          >
            {t(`studio.console.split.view.${view}`)}
          </button>
        ))}
      </div>
    </Group>
  );
}

/** How many slate cards sit across, and how many rows show at first. */
const SLATE_COLUMNS = 2;
const SLATE_ROWS = 4;

/**
 * Every slate as a card that draws it: one press readies it in preview.
 * A few rows show, the slate in preview always among them; the rest open
 * behind a card that counts them. The last card opens the editor.
 */
export function SlateCards({
  chosen,
  onChoose,
  slates,
  href,
  source,
  data,
}: {
  chosen: number | null;
  onChoose: (slate: number) => void;
  slates: SlateSummary[] | null;
  href?: string;
  source?: SlateSource;
  data: SlateData | null;
}) {
  const { t } = useTranslation();
  // Less the editor's card and the one that opens the rest.
  const more = useShowMore(
    slates ?? [],
    SLATE_COLUMNS * SLATE_ROWS - (href ? 2 : 1),
  );
  if (!slates) return null;
  let shown = more.shown;
  const picked = slates.find((slate) => slate.id === chosen);
  if (picked && !shown.includes(picked)) {
    shown = [...shown.slice(0, -1), picked];
  }
  return (
    <div
      className="grid grid-cols-2 gap-1"
      role="radiogroup"
      aria-label={t('studio.console.slate.label')}
      data-testid="slate-cards"
    >
      {shown.map((slate) => (
        <button
          key={slate.id}
          type="button"
          role="radio"
          aria-checked={chosen === slate.id}
          aria-label={slate.name}
          data-slate={slate.id}
          title={slate.name}
          onClick={() => onChoose(slate.id)}
          className={cn(
            'flex min-w-0 flex-col gap-1 rounded-md border p-1 text-left text-sm transition-colors',
            chosen === slate.id
              ? 'border-emerald-600 bg-emerald-600/10'
              : 'hover:bg-accent',
          )}
        >
          {source && data ? (
            <SlateThumb
              id={slate.id}
              version={slate.version}
              source={source}
              data={data}
            />
          ) : (
            <div className="bc-monitor" aria-hidden />
          )}
          <span className="truncate px-0.5 leading-tight">{slate.name}</span>
        </button>
      ))}
      {more.hidden > 0 || more.expanded ? (
        <button
          type="button"
          className="flex min-w-0 flex-col items-center justify-center gap-1 rounded-md border border-dashed p-2 text-center text-sm text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          data-testid="slate-cards-more"
          aria-expanded={more.expanded}
          onClick={more.expanded ? more.showFewer : more.showMore}
        >
          {more.expanded
            ? t('studio.console.slate.fewer')
            : t('studio.console.slate.more', {
                count: slates.length - shown.length,
              })}
        </button>
      ) : null}
      {href ? (
        <Link
          to={href}
          className="flex min-w-0 flex-col items-center justify-center gap-1 rounded-md border border-dashed p-2 text-center text-sm text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          data-testid="slate-cards-edit"
        >
          {slates.length === 0 ? (
            <span className="text-xs">{t('studio.console.slate.none')}</span>
          ) : null}
          <span>
            {slates.length === 0
              ? t('studio.console.slate.edit')
              : t('studio.console.slate.manage')}
          </span>
        </Link>
      ) : null}
    </div>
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
  onSave: SavePresets;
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
  const field = (
    <div className="flex min-w-0 gap-1.5">
      <Input
        id={id}
        className="min-w-0 flex-1"
        value={typeof params.notice === 'string' ? params.notice : ''}
        maxLength={LIMITS.NOTICE_MAX}
        onChange={(event) => set({ notice: event.target.value })}
      />
      {presets && typed && !presets.notices.includes(typed) ? (
        <Button
          type="button"
          variant="outline"
          onClick={() =>
            onSave((now) => ({ ...now, notices: [...now.notices, typed] }))
          }
        >
          {t('studio.console.presets.save')}
        </Button>
      ) : null}
    </div>
  );
  const picks = (
    <>
      {templates.map((text) => (
        <Button
          key={text}
          type="button"
          variant="secondary"
          size="sm"
          className="h-7 px-2 text-sm font-normal"
          onClick={() => set({ notice: text })}
        >
          {text}
        </Button>
      ))}
      {presets?.notices.map((text, at) => (
        <Chip
          key={text}
          label={text}
          removeLabel={t('studio.console.presets.remove', { what: text })}
          onPick={() => set({ notice: text })}
          onRemove={() =>
            onSave(
              (now) => ({
                ...now,
                notices: now.notices.filter((n) => n !== text),
              }),
              {
                what: text,
                back: (now) => ({
                  ...now,
                  notices: withBack(now.notices, text, at, (n) => n === text),
                }),
              },
            )
          }
        />
      ))}
    </>
  );
  const label = (
    <Label htmlFor={id} className="text-xs">
      {t('studio.console.field.notice')}
    </Label>
  );
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <div className="flex min-w-0 flex-col gap-1">
        {label}
        {field}
      </div>
      {/* One line that scrolls sideways, so the saved lines never push the
          tabs below them down. */}
      <div className="flex min-w-0 items-center gap-1.5 overflow-x-auto [&>*]:shrink-0">
        {picks}
      </div>
    </div>
  );
}

/** `list` with `item` back where it was, unless someone saved it again. */
function withBack<T>(
  list: T[],
  item: T,
  at: number,
  same: (each: T) => boolean,
): T[] {
  return list.some(same)
    ? list
    : [...list.slice(0, at), item, ...list.slice(at)];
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
    <span className="inline-flex h-7 max-w-64 items-center rounded-md bg-secondary text-sm">
      <button
        type="button"
        className="min-w-0 truncate py-0.5 pl-2 pr-1 text-left"
        title={label}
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
  onSave: SavePresets;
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
      {presets.lower_thirds.map((third, at) => {
        const label = third.role ? `${third.name} · ${third.role}` : third.name;
        const same = (each: LowerThirdPreset) =>
          each.name === third.name && each.role === third.role;
        return (
          <Chip
            key={label}
            label={label}
            removeLabel={t('studio.console.presets.remove', { what: label })}
            onPick={() => set({ name: third.name, role: third.role })}
            onRemove={() =>
              onSave(
                (now) => ({
                  ...now,
                  lower_thirds: now.lower_thirds.filter((each) => !same(each)),
                }),
                {
                  what: label,
                  back: (now) => ({
                    ...now,
                    lower_thirds: withBack(now.lower_thirds, third, at, same),
                  }),
                },
              )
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
            onSave((now) => ({
              ...now,
              lower_thirds: [...now.lower_thirds, { name, role }],
            }))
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
