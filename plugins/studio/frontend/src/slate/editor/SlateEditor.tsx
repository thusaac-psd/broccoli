import {
  RequestError,
  useErrorMessage,
  useServerNow,
} from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  EmptyState,
  Input,
  toast,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import {
  AlignCenterHorizontal,
  AlignCenterVertical,
  AlignEndHorizontal,
  AlignEndVertical,
  AlignHorizontalSpaceAround,
  AlignStartHorizontal,
  AlignStartVertical,
  AlignVerticalSpaceAround,
  Copy,
  Plus,
  Redo2,
  Trash2,
  Undo2,
} from 'lucide-react';
import {
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { useBlocker, useLocation } from 'react-router';

import { useBroadcastApi } from '../../console/api.ts';
import { useConsoleKey } from '../../console/console-key.ts';
import { consoleKeyLabel } from '../../console/key-label.ts';
import { KeyFailed } from '../../console/StudioConsole.tsx';
import { LIMITS } from '../../contract.gen.ts';
import type { Show } from '../../feed/types.ts';
import { useScreenFeed } from '../../feed/use-screen-feed.ts';
import { StaffOnly } from '../../StaffOnly.tsx';
import { StudioLinks } from '../../StudioLinks.tsx';
import { useVenue } from '../../venue/api.ts';
import { screensShowing } from '../../venue/usage.ts';
import { floorRooms } from '../floor.ts';
import {
  type Block,
  CANVAS,
  readSlate,
  type Slate,
  slatePictures,
  type StoredSlate,
} from '../model.ts';
import { SlateThumb } from '../SlateThumb.tsx';
import { type Asset, useSlatesApi } from './api.ts';
import { KINDS, newBlock } from './blocks.ts';
import { EditorCanvas } from './EditorCanvas.tsx';
import * as history from './history.ts';
import { Inspector } from './Inspector.tsx';
import { KitPanel } from './KitPanel.tsx';
import { Layers } from './Layers.tsx';
import * as ops from './ops.ts';
import { PicturesPanel } from './PicturesPanel.tsx';
import { TemplatePicker } from './TemplatePicker.tsx';

/**
 * The slate editor: the contest's slates, one open at a time, laid out on
 * the overlay's own renderer. Reads the contest with the console's key, so
 * live blocks show what a broadcast key reads and nothing more.
 */
export function SlateEditor() {
  const { t } = useTranslation();
  const { pathname } = useLocation();
  const contestId = Number(/\/contests\/(\d+)\//.exec(`${pathname}/`)?.[1]);
  if (!Number.isInteger(contestId)) {
    return (
      <EmptyState className="p-8">{t('studio.console.noContest')}</EmptyState>
    );
  }
  return (
    <StaffOnly>
      <KeyGate key={contestId} contestId={contestId} />
    </StaffOnly>
  );
}

function KeyGate({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const errorMessage = useErrorMessage();
  const broadcast = useBroadcastApi(contestId);
  const { key, retry } = useConsoleKey(
    contestId,
    consoleKeyLabel(user?.username ?? ''),
    broadcast.makeKey,
  );
  if (key.state === 'ready') {
    return <Workbench contestId={contestId} consoleKey={key.key} />;
  }
  return (
    <div className="p-4">
      {key.state === 'failed' ? (
        <KeyFailed
          message={errorMessage(key.error, t('studio.console.keyFailed'))}
          onRetry={retry}
        />
      ) : (
        <EmptyState>{t('studio.console.connecting')}</EmptyState>
      )}
    </div>
  );
}

/** The slate open in the editor: what the server last answered for it, and
    the editor's own copy. */
interface Open {
  base: StoredSlate;
  name: string;
  history: history.History<Slate>;
}

/** How often the editor reads which venue screens show the slate: a change on
    the Screens page is heard at once. */
const VENUE_POLL_MS = 30_000;

/** The align buttons, in toolbar order. */
const ALIGN_TOOLS = [
  ['left', AlignStartVertical],
  ['hcenter', AlignCenterVertical],
  ['right', AlignEndVertical],
  ['top', AlignStartHorizontal],
  ['vcenter', AlignCenterHorizontal],
  ['bottom', AlignEndHorizontal],
] as const;

/** The editor's views: the slates, the brand kit, the pictures. */
const VIEWS = ['slates', 'kit', 'pictures'] as const;
type View = (typeof VIEWS)[number];

const listKey = (contestId: number) => ['studio', String(contestId), 'slates'];

function Workbench({
  contestId,
  consoleKey,
}: {
  contestId: number;
  consoleKey: string;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const errorMessage = useErrorMessage();
  const queryClient = useQueryClient();
  const api = useSlatesApi(contestId);
  const feed = useScreenFeed(contestId, consoleKey, {
    staffShow: true,
    withDeliveryFeeds: true,
  });
  const now = useServerNow(1_000);
  const rooms = useMemo(
    () => floorRooms(feed.slates.floor),
    [feed.slates.floor],
  );
  const [confirm, confirmDialog] = useConfirmDialog();

  const listQuery = useQuery({
    queryKey: listKey(contestId),
    queryFn: api.list,
  });
  const listState = useQueryState(listQuery);
  const slates =
    listState.status === 'data'
      ? (listState.data as Awaited<ReturnType<typeof api.list>>).slates
      : null;
  const refreshList = useCallback(
    () => queryClient.invalidateQueries({ queryKey: listKey(contestId) }),
    [contestId, queryClient],
  );

  const assetsQuery = useQuery({
    queryKey: ['studio', String(contestId), 'assets'],
    queryFn: api.assets,
  });
  const assetsState = useQueryState(assetsQuery);
  const assets =
    assetsState.status === 'data' ? (assetsState.data as Asset[]) : null;
  useEffect(() => {
    if (assets) feed.slates.want(assets.map((a) => a.hash));
  }, [assets, feed.slates]);

  const { data: venue } = useVenue(contestId, { pace: VENUE_POLL_MS });

  const [open, setOpen] = useState<Open | null>(null);
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [conflict, setConflict] = useState(false);
  const [picking, setPicking] = useState(false);
  const [saving, setSaving] = useState(false);
  const clipboard = useRef<Block[]>([]);
  const slate = open?.history.present ?? null;
  const dirty = Boolean(
    open &&
      (open.name !== open.base.name ||
        JSON.stringify(open.history.present) !==
          JSON.stringify(open.base.slate)),
  );

  /** The paired venue screens the open slate is on: a save changes them. */
  const onScreens = open && venue ? screensShowing(venue, open.base.id) : 0;

  useEffect(() => {
    if (slate) feed.slates.want(slatePictures(slate));
  }, [slate, feed.slates]);

  const load = useCallback(
    (id: number) => {
      api.read(id).then(
        (stored) => {
          const parsed = readSlate(stored.slate);
          if (!parsed) {
            toast.error(t('studio.slates.editor.unreadable'));
            return;
          }
          setOpen({
            base: { ...stored, slate: parsed },
            name: stored.name,
            history: history.start(parsed),
          });
          setSelected(new Set());
        },
        (error: unknown) =>
          toast.error(
            errorMessage(error, t('studio.slates.editor.loadFailed')),
          ),
      );
    },
    [api, errorMessage, t],
  );

  // Opens the first slate once the list is in.
  useEffect(() => {
    if (!open && slates && slates.length > 0) load(slates[0]!.id);
  }, [open, slates, load]);

  /** Runs `go` now, or once the person agrees to drop unsaved changes. */
  const leaving = (go: () => void) => {
    if (!dirty) {
      go();
      return;
    }
    confirm({
      title: t('studio.slates.editor.discardTitle'),
      description: t('studio.slates.editor.discardBody'),
      confirmLabel: t('studio.slates.editor.discard'),
      destructive: true,
      onConfirm: go,
    });
  };

  const change = useCallback((next: Slate) => {
    setOpen((current) =>
      current
        ? { ...current, history: history.commit(current.history, next) }
        : current,
    );
  }, []);
  const gesture = useCallback((next: Slate) => {
    setOpen((current) =>
      current
        ? { ...current, history: history.preview(current.history, next) }
        : current,
    );
  }, []);
  const cancel = useCallback(() => {
    setOpen((current) =>
      current
        ? { ...current, history: history.cancel(current.history) }
        : current,
    );
  }, []);
  const step = useCallback((how: 'undo' | 'redo') => {
    setOpen((current) =>
      current
        ? {
            ...current,
            history:
              how === 'undo'
                ? history.undo(current.history)
                : history.redo(current.history),
          }
        : current,
    );
  }, []);

  const save = useCallback(
    async (over?: number) => {
      if (!open || saving) return;
      setSaving(true);
      const sent = { name: open.name, slate: open.history.present };
      try {
        const saved = await api.save(
          open.base.id,
          over ?? open.base.version,
          sent.name,
          sent.slate,
        );
        // What was changed while the save was under way stays unsaved.
        setOpen((current) =>
          current && current.base.id === saved.id
            ? {
                ...current,
                base: { ...saved, slate: sent.slate },
                name: current.name === sent.name ? saved.name : current.name,
              }
            : current,
        );
        setConflict(false);
        void refreshList();
        toast.success(t('studio.slates.editor.saved'));
      } catch (error) {
        // A refused save keeps the editor's copy as it is.
        if (
          error instanceof RequestError &&
          error.status === 409 &&
          error.code.endsWith('SLATE_CHANGED')
        ) {
          setConflict(true);
        } else {
          toast.error(
            errorMessage(error, t('studio.slates.editor.saveFailed')),
          );
        }
      } finally {
        setSaving(false);
      }
    },
    [api, errorMessage, open, refreshList, saving, t],
  );

  /** Saves the editor's copy over whatever was saved since. */
  const saveOver = async () => {
    if (!open) return;
    try {
      const latest = await api.read(open.base.id);
      await save(latest.version);
    } catch (error) {
      toast.error(errorMessage(error, t('studio.slates.editor.saveFailed')));
    }
  };

  const create = async (name: string, from?: Slate) => {
    try {
      const made = await api.create(name, from);
      await refreshList();
      load(made.id);
      return made;
    } catch (error) {
      toast.error(errorMessage(error, t('studio.slates.editor.createFailed')));
      return null;
    }
  };

  const remove = () => {
    if (!open) return;
    confirm({
      title: t('studio.slates.editor.deleteTitle', { name: open.base.name }),
      description: (
        <>
          {t('studio.slates.editor.deleteBody')}
          {onScreens > 0 ? (
            <span
              className="mt-2 block font-medium text-foreground"
              data-testid="slate-delete-screens"
            >
              {t('studio.slates.editor.deleteOnScreens', { count: onScreens })}
            </span>
          ) : null}
        </>
      ),
      confirmLabel: t('studio.slates.editor.delete'),
      destructive: true,
      onConfirm: async () => {
        await api.remove(open.base.id);
        // The list first: with nothing open its first slate opens, which
        // must not be the one just deleted.
        await refreshList();
        setOpen(null);
      },
    });
  };

  const exportJson = () => {
    if (!open) return;
    const body = JSON.stringify(
      { name: open.name, slate: open.history.present },
      null,
      2,
    );
    const url = URL.createObjectURL(
      new Blob([body], { type: 'application/json' }),
    );
    const a = document.createElement('a');
    a.href = url;
    a.download = `${open.name}.slate.json`;
    a.click();
    URL.revokeObjectURL(url);
  };

  const importInput = useRef<HTMLInputElement>(null);
  const importJson = async (file: File) => {
    let parsed: { name?: unknown; slate?: unknown };
    try {
      parsed = JSON.parse(await file.text()) as typeof parsed;
    } catch {
      toast.error(t('studio.slates.editor.importBad'));
      return;
    }
    const imported = readSlate(parsed.slate);
    if (!imported) {
      toast.error(t('studio.slates.editor.importBad'));
      return;
    }
    const name =
      typeof parsed.name === 'string' && parsed.name.trim()
        ? parsed.name.trim().slice(0, 80)
        : file.name.replace(/\.slate\.json$|\.json$/, '').slice(0, 80);
    const made = await create(name, imported);
    if (!made) return;
    // Pictures are named by hash: say which this contest lacks.
    const have = new Set((assets ?? []).map((a) => a.hash));
    const missing = slatePictures(imported).filter((hash) => !have.has(hash));
    if (missing.length > 0) {
      toast.warning(
        t('studio.slates.editor.importMissing', {
          count: missing.length,
          hashes: format.list(missing.map((h) => h.slice(0, 8))),
        }),
      );
    }
  };

  const refreshAssets = useCallback(
    () =>
      queryClient.invalidateQueries({
        queryKey: ['studio', String(contestId), 'assets'],
      }),
    [contestId, queryClient],
  );
  // A failed upload rejects: the field it was started from says why.
  const upload = async (file: File): Promise<Asset> => {
    const asset = await api.upload(file);
    await refreshAssets();
    return asset;
  };
  const deleteAsset = async (hash: string) => {
    await api.removeAsset(hash);
    await refreshAssets();
  };

  // The keys: never while typing in a field.
  const [view, setView] = useState<View>('slates');
  const [kitDirty, setKitDirty] = useState(false);
  const latest = useRef({ open, selected, save, step, change, view });
  latest.current = { open, selected, save, step, change, view };
  useEffect(() => {
    const typing = (target: EventTarget | null) =>
      target instanceof HTMLElement &&
      (target.isContentEditable ||
        ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName));
    const onKey = (event: KeyboardEvent) => {
      const {
        open: o,
        selected: sel,
        save: s,
        step: st,
        change: ch,
        view: v,
      } = latest.current;
      if (!o || v !== 'slates') return;
      const mod = event.ctrlKey || event.metaKey;
      if (mod && event.key.toLowerCase() === 's') {
        event.preventDefault();
        void s();
        return;
      }
      if (typing(event.target)) return;
      const present = o.history.present;
      if (mod && event.key.toLowerCase() === 'z') {
        event.preventDefault();
        st(event.shiftKey ? 'redo' : 'undo');
      } else if (mod && event.key.toLowerCase() === 'y') {
        event.preventDefault();
        st('redo');
      } else if (mod && event.key.toLowerCase() === 'a') {
        event.preventDefault();
        setSelected(new Set(present.blocks.map((b) => b.id)));
      } else if (mod && event.key.toLowerCase() === 'd') {
        event.preventDefault();
        const { slate: next, added } = ops.duplicate(present, sel);
        ch(next);
        setSelected(new Set(added));
      } else if (mod && event.key.toLowerCase() === 'c') {
        clipboard.current = present.blocks.filter((b) => sel.has(b.id));
      } else if (mod && event.key.toLowerCase() === 'v') {
        if (clipboard.current.length === 0) return;
        event.preventDefault();
        const { slate: next, added } = ops.insertCopies(
          present,
          clipboard.current,
        );
        ch(next);
        setSelected(new Set(added));
      } else if (event.key === 'Delete' || event.key === 'Backspace') {
        if (sel.size === 0) return;
        event.preventDefault();
        ch(ops.remove(present, sel));
        setSelected(new Set());
      } else if (event.key.startsWith('Arrow') && sel.size > 0) {
        event.preventDefault();
        const by = event.shiftKey ? 10 : 1;
        const [dx, dy] =
          event.key === 'ArrowLeft'
            ? [-by, 0]
            : event.key === 'ArrowRight'
              ? [by, 0]
              : event.key === 'ArrowUp'
                ? [0, -by]
                : [0, by];
        ch(ops.nudge(present, sel, dx, dy));
      } else if (event.key === 'Escape' && !event.defaultPrevented) {
        setSelected(new Set());
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  // Leaving the page with unsaved changes asks first, by a link or by
  // closing it.
  const unsaved = dirty || kitDirty;
  const blocker = useBlocker(
    ({ currentLocation, nextLocation }) =>
      unsaved && currentLocation.pathname !== nextLocation.pathname,
  );
  useEffect(() => {
    if (!unsaved) return;
    const onLeave = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener('beforeunload', onLeave);
    return () => window.removeEventListener('beforeunload', onLeave);
  }, [unsaved]);

  const viewport = useRef<HTMLDivElement>(null);
  const [zoom, setZoom] = useState<'fit' | 1>('fit');
  const [safeArea, setSafeArea] = useState(false);
  const [fitScale, setFitScale] = useState(0.5);
  useLayoutEffect(() => {
    const el = viewport.current;
    if (!el) return;
    const fit = () =>
      setFitScale(
        Math.max(
          0.1,
          Math.min(
            (el.clientWidth - 2) / CANVAS.w,
            (el.clientHeight - 2) / CANVAS.h,
          ),
        ),
      );
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(el);
    return () => observer.disconnect();
    // The viewport is drawn again when the slate opens or the view returns.
  }, [open !== null, view]);
  const scale = zoom === 'fit' ? fitScale : 1;

  const block =
    slate && selected.size === 1
      ? (slate.blocks.find((b) => selected.has(b.id)) ?? null)
      : null;
  const contest = feed.contest.data;
  const data = useMemo(
    () =>
      contest
        ? {
            contest,
            board: feed.board.data,
            runs: feed.runs.data,
            now,
            kit: feed.slates.kit,
            floor: feed.slates.floor,
            deliveries: feed.slates.deliveries,
          }
        : null,
    [
      contest,
      feed.board.data,
      feed.runs.data,
      now,
      feed.slates.kit,
      feed.slates.floor,
      feed.slates.deliveries,
    ],
  );

  const select = (ids: string[], toggle: boolean) =>
    setSelected((current) => {
      if (!toggle) return new Set(ids);
      const next = new Set(current);
      for (const id of ids) {
        if (next.has(id)) next.delete(id);
        else next.add(id);
      }
      return next;
    });

  const origin = typeof window === 'undefined' ? '' : window.location.origin;
  const addBlock = (kind: (typeof KINDS)[number]) => {
    if (!slate) return;
    const next = ops.add(
      slate,
      newBlock(kind, {
        text: t('studio.slates.editor.newText'),
        url: `${origin}/contests/${contestId}`,
      }),
    );
    if (next === slate) {
      toast.error(t('studio.slates.editor.full', { max: ops.BLOCKS_MAX }));
      return;
    }
    change(next);
    setSelected(new Set([next.blocks[next.blocks.length - 1]!.id]));
  };

  const tool = (
    label: string,
    icon: ReactNode,
    onClick: () => void,
    disabled = false,
    testId?: string,
  ) => (
    <Button
      type="button"
      variant="ghost"
      size="icon"
      className="size-8"
      title={label}
      aria-label={label}
      disabled={disabled}
      onClick={onClick}
      data-testid={testId}
    >
      {icon}
    </Button>
  );

  return (
    <div className="flex h-svh min-h-[36rem] flex-col">
      <div className="border-b px-3 py-1.5">
        <StudioLinks contestId={contestId} />
      </div>
      <div className="flex flex-wrap items-center gap-2 border-b px-3 py-2">
        <h1 className="text-sm font-semibold">{t('studio.slates.title')}</h1>
        <div
          className="mr-2 flex rounded-md border p-0.5"
          role="tablist"
          aria-label={t('studio.slates.title')}
        >
          {VIEWS.map((v) => (
            <button
              key={v}
              type="button"
              role="tab"
              aria-selected={view === v}
              data-view={v}
              onClick={() => setView(v)}
              className={cn(
                'h-7 whitespace-nowrap rounded px-2.5 text-sm transition-colors',
                view === v
                  ? 'bg-secondary font-medium'
                  : 'text-muted-foreground hover:text-foreground',
              )}
            >
              {t(`studio.slates.views.${v}`)}
              {(v === 'slates' && dirty) || (v === 'kit' && kitDirty) ? (
                <span
                  aria-hidden
                  className="ml-1.5 inline-block size-1.5 rounded-full bg-amber-500 align-middle"
                />
              ) : null}
            </button>
          ))}
        </div>
        {view === 'slates' ? (
          <>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  data-testid="slate-menu"
                >
                  {t('studio.slates.editor.slateMenu')}
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent
                align="start"
                className="max-h-[70svh] overflow-y-auto"
              >
                {/* Below lg the rail of slates has no room: they are here. */}
                <DropdownMenuRadioGroup
                  className="lg:hidden"
                  value={open ? String(open.base.id) : ''}
                  onValueChange={(id) => {
                    if (Number(id) !== open?.base.id) {
                      leaving(() => load(Number(id)));
                    }
                  }}
                >
                  {(slates ?? []).map((s) => (
                    <DropdownMenuRadioItem key={s.id} value={String(s.id)}>
                      <span className="max-w-64 truncate">{s.name}</span>
                    </DropdownMenuRadioItem>
                  ))}
                  <DropdownMenuSeparator />
                </DropdownMenuRadioGroup>
                <DropdownMenuItem
                  onSelect={() =>
                    leaving(
                      () => void create(t('studio.slates.editor.untitled')),
                    )
                  }
                >
                  {t('studio.slates.editor.new')}
                </DropdownMenuItem>
                <DropdownMenuItem
                  onSelect={() => leaving(() => setPicking(true))}
                >
                  {t('studio.slates.editor.fromTemplate')}
                </DropdownMenuItem>
                <DropdownMenuItem
                  disabled={!open}
                  onSelect={() =>
                    open &&
                    leaving(
                      () =>
                        void create(
                          t('studio.slates.editor.copyName', {
                            name: open.name,
                          }).slice(0, 80),
                          open.history.present,
                        ),
                    )
                  }
                >
                  {t('studio.slates.editor.duplicateSlate')}
                </DropdownMenuItem>
                <DropdownMenuSeparator />
                <DropdownMenuItem onSelect={() => importInput.current?.click()}>
                  {t('studio.slates.editor.import')}
                </DropdownMenuItem>
                <DropdownMenuItem disabled={!open} onSelect={exportJson}>
                  {t('studio.slates.editor.export')}
                </DropdownMenuItem>
                <DropdownMenuSeparator />
                <DropdownMenuItem
                  disabled={!open}
                  onSelect={remove}
                  className="text-destructive"
                >
                  {t('studio.slates.editor.delete')}
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
            <input
              ref={importInput}
              type="file"
              accept="application/json,.json"
              className="hidden"
              aria-label={t('studio.slates.editor.import')}
              onChange={(event) => {
                const file = event.target.files?.[0];
                if (file) leaving(() => void importJson(file));
                event.target.value = '';
              }}
            />
            {open ? (
              <Input
                className="h-8 w-48"
                value={open.name}
                maxLength={LIMITS.SLATE_NAME_MAX}
                aria-label={t('studio.slates.editor.name')}
                onChange={(event) =>
                  setOpen({ ...open, name: event.target.value })
                }
              />
            ) : null}
          </>
        ) : null}
        <div className="ml-auto flex items-center gap-2">
          {view === 'slates' && onScreens > 0 ? (
            <span
              className="text-xs text-muted-foreground"
              data-testid="slate-on-screens"
            >
              {t('studio.slates.editor.onScreens', { count: onScreens })}
            </span>
          ) : null}
          {view === 'slates' && dirty ? (
            <span
              className="text-xs text-amber-700 dark:text-amber-400"
              data-testid="slate-dirty"
            >
              {t('studio.slates.editor.unsaved')}
            </span>
          ) : null}
          {view === 'slates' ? (
            <Button
              type="button"
              size="sm"
              disabled={!open || !dirty || saving || !open.name.trim()}
              onClick={() => void save()}
              data-testid="slate-save"
            >
              {t('studio.slates.editor.save')}
            </Button>
          ) : null}
        </div>
      </div>

      {/* A kit with unsaved changes stays, unseen, under the other views: it
          holds them. */}
      {view === 'kit' || kitDirty ? (
        <div className={view === 'kit' ? 'contents' : 'hidden'}>
          <KitPanel
            api={api}
            assets={assets}
            artwork={feed.slates.artwork}
            want={feed.slates.want}
            onUpload={upload}
            preview={slate && data ? { slate, data } : null}
            onDirty={setKitDirty}
            slateUp={slateUp(feed.show.data)}
          />
        </div>
      ) : null}
      {view === 'kit' ? null : view === 'pictures' ? (
        <PicturesPanel
          assets={assets}
          artwork={feed.slates.artwork}
          slates={slates}
          kit={feed.slates.kit}
          onUpload={upload}
          onDelete={deleteAsset}
        />
      ) : !open || !slate ? (
        <div className="p-6">
          {slates && slates.length === 0 ? (
            <EmptyState>
              <div className="flex flex-col items-center gap-3">
                <span>{t('studio.slates.editor.none')}</span>
                <div className="flex gap-2">
                  <Button
                    type="button"
                    onClick={() => setPicking(true)}
                    data-testid="slate-first-template"
                  >
                    {t('studio.slates.editor.fromTemplate')}
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    onClick={() =>
                      void create(t('studio.slates.editor.untitled'))
                    }
                    data-testid="slate-first"
                  >
                    {t('studio.slates.editor.new')}
                  </Button>
                </div>
              </div>
            </EmptyState>
          ) : (
            <EmptyState>{t('studio.console.connecting')}</EmptyState>
          )}
        </div>
      ) : (
        <div className="grid min-h-0 flex-1 lg:grid-cols-[10rem_minmax(0,1fr)_18rem]">
          <nav
            className="flex min-h-0 flex-col gap-2 overflow-y-auto border-r p-2 max-lg:hidden!"
            aria-label={t('studio.slates.editor.pick')}
            data-testid="slate-rail"
          >
            <Button
              type="button"
              size="sm"
              variant="outline"
              className="h-8 w-full"
              onClick={() =>
                leaving(() => void create(t('studio.slates.editor.untitled')))
              }
              data-testid="slate-new"
            >
              <Plus />
              {t('studio.slates.editor.new')}
            </Button>
            {(slates ?? []).map((s) => {
              const current = s.id === open.base.id;
              return (
                <button
                  key={s.id}
                  type="button"
                  aria-current={current ? 'page' : undefined}
                  data-slate={s.id}
                  title={s.name}
                  onClick={() => current || leaving(() => load(s.id))}
                  className={cn(
                    'flex min-w-0 flex-col gap-1 rounded-md border p-1 text-left text-xs transition-colors',
                    current
                      ? 'border-sky-600 bg-sky-600/10'
                      : 'hover:bg-accent',
                  )}
                >
                  {data ? (
                    <SlateThumb
                      id={s.id}
                      version={s.version}
                      source={feed.slates}
                      data={data}
                      draft={current ? slate : undefined}
                    />
                  ) : null}
                  <span className="truncate px-0.5">
                    {current ? open.name || s.name : s.name}
                  </span>
                </button>
              );
            })}
          </nav>
          <div className="flex min-h-0 min-w-0 flex-col">
            <div
              className="flex flex-wrap items-center gap-0.5 border-b px-2 py-1"
              role="toolbar"
              aria-label={t('studio.slates.editor.tools')}
            >
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    className="mr-1 h-8"
                    data-testid="slate-add"
                  >
                    <Plus />
                    {t('studio.slates.editor.add')}
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start">
                  {KINDS.map((kind) => (
                    <DropdownMenuItem
                      key={kind}
                      onSelect={() => addBlock(kind)}
                      data-add={kind}
                    >
                      {t(`studio.slates.editor.kinds.${kind}`)}
                    </DropdownMenuItem>
                  ))}
                </DropdownMenuContent>
              </DropdownMenu>
              {tool(
                t('studio.slates.editor.undo'),
                <Undo2 />,
                () => step('undo'),
                open.history.past.length === 0,
                'slate-undo',
              )}
              {tool(
                t('studio.slates.editor.redo'),
                <Redo2 />,
                () => step('redo'),
                open.history.future.length === 0,
                'slate-redo',
              )}
              <span className="mx-1 h-5 w-px bg-border" aria-hidden />
              {tool(
                t('studio.slates.editor.duplicate'),
                <Copy />,
                () => {
                  const { slate: next, added } = ops.duplicate(slate, selected);
                  change(next);
                  setSelected(new Set(added));
                },
                selected.size === 0,
              )}
              {tool(
                t('studio.slates.editor.deleteBlocks'),
                <Trash2 />,
                () => {
                  change(ops.remove(slate, selected));
                  setSelected(new Set());
                },
                selected.size === 0,
              )}
              <span className="mx-1 h-5 w-px bg-border" aria-hidden />
              {ALIGN_TOOLS.map(([how, Icon]) => (
                <span key={how}>
                  {tool(
                    t(`studio.slates.editor.align.${how}`),
                    <Icon />,
                    () => change(ops.align(slate, selected, how)),
                    selected.size === 0,
                    `slate-align-${how}`,
                  )}
                </span>
              ))}
              {tool(
                t('studio.slates.editor.distributeX'),
                <AlignHorizontalSpaceAround />,
                () => change(ops.distribute(slate, selected, 'x')),
                selected.size < 3,
              )}
              {tool(
                t('studio.slates.editor.distributeY'),
                <AlignVerticalSpaceAround />,
                () => change(ops.distribute(slate, selected, 'y')),
                selected.size < 3,
              )}
              <div className="ml-auto flex items-center gap-1">
                <Button
                  type="button"
                  size="sm"
                  variant={safeArea ? 'secondary' : 'ghost'}
                  className="h-8"
                  aria-pressed={safeArea}
                  onClick={() => setSafeArea((on) => !on)}
                  data-testid="slate-safe-area"
                >
                  {t('studio.slates.editor.safeArea')}
                </Button>
                <span className="mx-1 h-5 w-px bg-border" aria-hidden />
                <Button
                  type="button"
                  size="sm"
                  variant={zoom === 'fit' ? 'secondary' : 'ghost'}
                  className="h-8"
                  onClick={() => setZoom('fit')}
                >
                  {t('studio.slates.editor.zoomFit')}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant={zoom === 1 ? 'secondary' : 'ghost'}
                  className="h-8"
                  onClick={() => setZoom(1)}
                >
                  100%
                </Button>
              </div>
            </div>
            <div
              ref={viewport}
              className={cn(
                'min-h-0 flex-1 bg-muted/40 p-3',
                zoom === 1
                  ? 'overflow-auto'
                  : 'flex items-center justify-center overflow-hidden',
              )}
            >
              {data ? (
                <EditorCanvas
                  slate={slate}
                  selected={selected}
                  scale={zoom === 'fit' ? Math.max(0.1, scale - 0.02) : scale}
                  data={data}
                  safeArea={safeArea}
                  artwork={feed.slates.artwork}
                  onSelect={select}
                  onGesture={gesture}
                  onCommit={change}
                  onCancel={cancel}
                />
              ) : null}
            </div>
            <div className="max-h-[38%] shrink-0 overflow-y-auto border-t p-3">
              <Layers
                slate={slate}
                selected={selected}
                onSelect={select}
                onChange={change}
              />
            </div>
          </div>
          <aside className="flex min-h-0 flex-col gap-4 overflow-y-auto border-l p-3">
            <Inspector
              block={block}
              slate={slate}
              assets={assets}
              artwork={feed.slates.artwork}
              kit={feed.slates.kit}
              rooms={rooms}
              deliveryFeeds={feed.slates.deliveries?.feeds ?? null}
              onProps={(patch) =>
                block && change(ops.setProps(slate, block.id, patch))
              }
              onPlace={(rect) =>
                block && change(ops.place(slate, block.id, rect))
              }
              onBackground={(background) => change({ ...slate, background })}
              onUpload={upload}
            />
          </aside>
        </div>
      )}

      {picking ? (
        <TemplatePicker
          data={data}
          source={feed.slates}
          onClose={() => setPicking(false)}
          onUse={(name, slate) => {
            setPicking(false);
            void create(name, slate);
          }}
        />
      ) : null}
      <Dialog open={conflict} onOpenChange={setConflict}>
        <DialogContent data-testid="slate-conflict">
          <DialogHeader>
            <DialogTitle>{t('studio.slates.editor.conflictTitle')}</DialogTitle>
            <DialogDescription>
              {t('studio.slates.editor.conflictBody')}
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              onClick={() => {
                setConflict(false);
                if (open) load(open.base.id);
              }}
            >
              {t('studio.slates.editor.conflictReload')}
            </Button>
            <Button
              type="button"
              onClick={() => void saveOver()}
              data-testid="slate-save-over"
            >
              {t('studio.slates.editor.conflictOverwrite')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      {confirmDialog}
      <Dialog
        open={blocker.state === 'blocked'}
        onOpenChange={(next) => {
          if (!next && blocker.state === 'blocked') blocker.reset();
        }}
      >
        <DialogContent
          className="max-w-md"
          fullScreenOnPhone={false}
          data-testid="slate-leave"
        >
          <DialogHeader>
            <DialogTitle>{t('studio.slates.editor.discardTitle')}</DialogTitle>
            <DialogDescription>
              {t(
                dirty
                  ? 'studio.slates.editor.discardBody'
                  : 'studio.slates.kit.discardBody',
              )}
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              onClick={() => blocker.reset?.()}
            >
              {t('studio.slates.editor.stay')}
            </Button>
            <Button
              type="button"
              variant="destructive"
              onClick={() => blocker.proceed?.()}
            >
              {t('studio.slates.editor.discard')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

/** Where the show has a slate up now, program first. */
function slateUp(show: Show | null): 'program' | 'preview' | null {
  if (show?.program.scene === 'slate') return 'program';
  if (show?.preview?.scene === 'slate') return 'preview';
  return null;
}
