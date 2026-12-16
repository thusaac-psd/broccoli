import { RequestError, useErrorMessage } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  EmptyState,
  Input,
  toast,
  useConfirmDialog,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { X } from 'lucide-react';
import {
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';

import type { Pictures } from '../../feed/use-screen-feed.ts';
import {
  contrast,
  EMPTY_KIT,
  type Kit,
  kitPictures,
  type KitSlot,
  plateOf,
  readKit,
  SPONSORS_MAX,
  TEXT_CONTRAST,
  TONE,
  type Tone,
} from '../kit.ts';
import { CANVAS, type Slate } from '../model.ts';
import { SlateCanvas, type SlateData } from '../SlateCanvas.tsx';
import type { Asset, useSlatesApi } from './api.ts';
import { DropMark, Grip } from './Grip.tsx';
import { Field, PicturePicker, Segmented } from './Inspector.tsx';
import { measureLogo } from './luma.ts';
import { useReorder } from './reorder.ts';
import type { Upload } from './uploads.tsx';

/** The theme's own colours, as `screen.css` sets them per tone. */
const THEME_COLOUR: Record<Tone, Record<'accent' | 'secondary', string>> = {
  dark: { accent: '#d4a72c', secondary: '#8fb3e0' },
  light: { accent: '#7a5c00', secondary: '#2f5d93' },
};

const SLOTS: readonly KitSlot[] = ['logo', 'wordmark', 'background'];
const TONES: readonly Tone[] = ['dark', 'light'];

interface Props {
  api: ReturnType<typeof useSlatesApi>;
  assets: Asset[] | null;
  artwork: Pictures;
  want: (hashes: string[]) => void;
  onUpload: Upload;
  /** The slate open in the editor, drawn with the kit as it is edited. */
  preview: { slate: Slate; data: SlateData } | null;
  /** The kit has changes not saved. */
  onDirty: (dirty: boolean) => void;
  /**
   * Where a slate is up now: slates read the kit live, so a save redraws a
   * slate on program (or ready in preview) at once.
   */
  slateUp: 'program' | 'preview' | null;
}

interface Loaded {
  version: number;
  saved: Kit;
  draft: Kit;
}

/**
 * The contest's brand kit: the pictures and colours every slate binds to,
 * edited as a draft and saved as one, with the open slate drawn beside it.
 */
export function KitPanel({
  api,
  assets,
  artwork,
  want,
  onUpload,
  preview,
  onDirty,
  slateUp,
}: Props) {
  const { t } = useTranslation();
  const [confirm, confirmDialog] = useConfirmDialog();
  const errorMessage = useErrorMessage();
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [failed, setFailed] = useState(false);
  const [saving, setSaving] = useState(false);
  const [conflict, setConflict] = useState(false);

  const load = useCallback(() => {
    setFailed(false);
    api.kit().then(
      (stored) => {
        const kit = readKit(stored.kit);
        setLoaded({ version: stored.version, saved: kit, draft: kit });
        setConflict(false);
      },
      (error: unknown) => {
        setFailed(true);
        toast.error(errorMessage(error, t('studio.slates.kit.loadFailed')));
      },
    );
  }, [api, errorMessage, t]);
  useEffect(load, [load]);

  const draft = loaded?.draft ?? EMPTY_KIT;
  const dirty = Boolean(
    loaded && JSON.stringify(loaded.draft) !== JSON.stringify(loaded.saved),
  );
  useEffect(() => onDirty(dirty), [dirty, onDirty]);
  useEffect(() => want(kitPictures(draft)), [draft, want]);

  const set = (patch: Partial<Kit>) =>
    setLoaded((current) =>
      current ? { ...current, draft: { ...current.draft, ...patch } } : current,
    );

  const save = async (over = false) => {
    if (!loaded) return;
    setSaving(true);
    try {
      // Saving over someone else's save reads their version first.
      const version = over ? (await api.kit()).version : loaded.version;
      const stored = await api.saveKit(version, loaded.draft);
      const kit = readKit(stored.kit);
      setLoaded({ version: stored.version, saved: kit, draft: kit });
      setConflict(false);
      toast.success(t('studio.slates.kit.saved'));
    } catch (error) {
      if (
        error instanceof RequestError &&
        error.status === 409 &&
        error.code.endsWith('KIT_CHANGED')
      ) {
        setConflict(true);
      } else {
        toast.error(errorMessage(error, t('studio.slates.kit.saveFailed')));
      }
    } finally {
      setSaving(false);
    }
  };

  // A slate up now changes the moment the kit saves, unlike a slate edit,
  // which goes on air only when it is taken again.
  const ask = (over = false) => {
    if (!slateUp) {
      void save(over);
      return;
    }
    confirm({
      title: t(`studio.slates.kit.upTitle.${slateUp}`),
      description: t(`studio.slates.kit.upBody.${slateUp}`),
      confirmLabel: t('studio.slates.kit.upSave'),
      onConfirm: () => save(over),
    });
  };

  const addSponsor = async (hash: string) => {
    if (draft.sponsors.some((s) => s.asset === hash)) return;
    if (draft.sponsors.length >= SPONSORS_MAX) {
      toast.error(t('studio.slates.kit.sponsorsFull', { max: SPONSORS_MAX }));
      return;
    }
    want([hash]);
    const url = await waitFor(() => artwork(hash));
    const { luma, opaque } = url
      ? await measureLogo(url)
      : { luma: 0.5, opaque: false };
    setLoaded((current) =>
      current
        ? {
            ...current,
            draft: {
              ...current.draft,
              sponsors: [
                ...current.draft.sponsors,
                { asset: hash, luma, ...(opaque ? { opaque } : {}) },
              ],
            },
          }
        : current,
    );
  };

  // A logo that fills its picture is drawn on a card: whether it does is
  // measured as it is set, as a sponsor's is.
  const setPicture = async (slot: KitSlot, hash: string | undefined) => {
    if (slot !== 'logo') {
      set({ [slot]: hash });
      return;
    }
    set({ logo: hash, logo_opaque: undefined });
    if (!hash) return;
    want([hash]);
    const url = await waitFor(() => artwork(hash));
    const opaque = url ? (await measureLogo(url)).opaque : false;
    setLoaded((current) =>
      current && current.draft.logo === hash
        ? {
            ...current,
            draft: {
              ...current.draft,
              logo_opaque: opaque || undefined,
            },
          }
        : current,
    );
  };

  if (!loaded) {
    return (
      <div className="p-6">
        {failed ? (
          <EmptyState>
            <div className="flex flex-col items-center gap-3">
              <span>{t('studio.slates.kit.loadFailed')}</span>
              <Button type="button" variant="outline" onClick={load}>
                {t('studio.slates.kit.retry')}
              </Button>
            </div>
          </EmptyState>
        ) : (
          <EmptyState>{t('studio.console.connecting')}</EmptyState>
        )}
      </div>
    );
  }

  const named = (hash: string) =>
    assets?.find((a) => a.hash === hash)?.name ?? hash.slice(0, 8);

  return (
    <div
      className="grid min-h-0 flex-1 lg:grid-cols-[26rem_minmax(0,1fr)]"
      data-testid="kit-panel"
    >
      <div className="flex min-h-0 flex-col border-r">
        <div className="flex items-center gap-2 border-b px-3 py-2">
          <h2 className="text-sm font-semibold">
            {t('studio.slates.kit.title')}
          </h2>
          <div className="ml-auto flex items-center gap-2">
            {dirty ? (
              <span
                className="text-xs text-amber-700 dark:text-amber-400"
                data-testid="kit-dirty"
              >
                {t('studio.slates.editor.unsaved')}
              </span>
            ) : null}
            <Button
              type="button"
              size="sm"
              variant="ghost"
              disabled={!dirty || saving}
              onClick={() => set(loaded.saved)}
            >
              {t('studio.slates.kit.revert')}
            </Button>
            <Button
              type="button"
              size="sm"
              disabled={!dirty || saving}
              onClick={() => ask()}
              data-testid="kit-save"
            >
              {t('studio.slates.editor.save')}
            </Button>
          </div>
        </div>
        {conflict ? (
          <div
            className="flex flex-wrap items-center gap-2 border-b bg-amber-500/10 px-3 py-2 text-sm"
            role="alert"
            data-testid="kit-conflict"
          >
            <span className="min-w-0 flex-1">
              {t('studio.slates.kit.conflict')}
            </span>
            <Button type="button" size="sm" variant="outline" onClick={load}>
              {t('studio.slates.editor.conflictReload')}
            </Button>
            <Button
              type="button"
              size="sm"
              onClick={() => ask(true)}
              data-testid="kit-save-over"
            >
              {t('studio.slates.editor.conflictOverwrite')}
            </Button>
          </div>
        ) : null}
        <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-3">
          <Segmented
            label={t('studio.slates.kit.tone')}
            value={draft.tone}
            options={TONES.map((tone) => ({
              value: tone,
              label: t(`studio.slates.kit.tones.${tone}`),
            }))}
            onChange={(tone) => set({ tone })}
          />
          <Section title={t('studio.slates.kit.colours')}>
            <ColourField
              role="accent"
              kit={draft}
              onChange={(accent) => set({ accent })}
            />
            <ColourField
              role="secondary"
              kit={draft}
              onChange={(secondary) => set({ secondary })}
            />
          </Section>
          <Section title={t('studio.slates.kit.pictures')}>
            <p className="text-xs text-muted-foreground">
              {t('studio.slates.editor.uploadHint')}
            </p>
            {SLOTS.map((slot) => (
              <PicturePicker
                key={slot}
                label={t(`studio.slates.editor.kit.${slot}`)}
                value={draft[slot] ?? null}
                assets={assets}
                artwork={artwork}
                kit={false}
                compact
                onChange={(hash) => void setPicture(slot, hash)}
                onClear={() => void setPicture(slot, undefined)}
                onUpload={onUpload}
                testId={`kit-slot-${slot}`}
              />
            ))}
          </Section>
          <Sponsors
            kit={draft}
            assets={assets}
            artwork={artwork}
            named={named}
            onAdd={(hash) => void addSponsor(hash)}
            onUpload={onUpload}
            onChange={(sponsors) => set({ sponsors })}
          />
        </div>
      </div>
      <div className="flex min-h-0 min-w-0 flex-col gap-2 bg-muted/40 p-3">
        <span className="text-xs font-medium text-muted-foreground">
          {t('studio.slates.kit.preview')}
        </span>
        {preview ? (
          <Preview
            slate={preview.slate}
            data={{ ...preview.data, kit: draft }}
            artwork={artwork}
          />
        ) : (
          <p className="text-sm text-muted-foreground">
            {t('studio.slates.kit.noPreview')}
          </p>
        )}
      </div>
      {confirmDialog}
    </div>
  );
}

/** Resolves with what `read` answers once it answers, or null after ~2s. */
async function waitFor(
  read: () => string | null | undefined,
): Promise<string | null> {
  for (let i = 0; i < 40; i++) {
    const value = read();
    if (value) return value;
    await new Promise((done) => requestAnimationFrame(() => done(null)));
  }
  return read() ?? null;
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-3">
      <h3 className="text-sm font-semibold">{title}</h3>
      {children}
    </section>
  );
}

/** A kit colour: picked or typed, with how it reads as text on the frame. */
function ColourField({
  role,
  kit,
  onChange,
}: {
  role: 'accent' | 'secondary';
  kit: Kit;
  onChange: (value: string | undefined) => void;
}) {
  const { t } = useTranslation();
  const value = kit[role];
  const [typed, setTyped] = useState(value ?? '');
  useEffect(() => setTyped(value ?? ''), [value]);
  const ratio = value ? contrast(value, TONE[kit.tone].ground) : null;
  const passes = ratio !== null && ratio >= TEXT_CONTRAST;
  return (
    <Field label={t(`studio.slates.kit.${role}`)}>
      {(id) => (
        <div className="flex flex-col gap-1" data-colour={role}>
          <div className="flex items-center gap-2">
            <input
              type="color"
              aria-label={t(`studio.slates.kit.${role}`)}
              className="h-8 w-10 shrink-0 cursor-pointer rounded border bg-transparent p-0.5"
              value={value ?? THEME_COLOUR[kit.tone][role]}
              onChange={(event) => onChange(event.target.value.toLowerCase())}
            />
            <Input
              id={id}
              className="h-8 w-28 font-mono"
              value={typed}
              maxLength={7}
              placeholder={THEME_COLOUR[kit.tone][role]}
              onChange={(event) => {
                const next = event.target.value.trim().toLowerCase();
                setTyped(next);
                if (/^#[0-9a-f]{6}$/.test(next)) onChange(next);
                if (next === '') onChange(undefined);
              }}
            />
            {value ? (
              <WithTooltip content={t('studio.slates.kit.useTheme')}>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  className="size-8"
                  aria-label={t('studio.slates.kit.useTheme')}
                  onClick={() => onChange(undefined)}
                >
                  <X />
                </Button>
              </WithTooltip>
            ) : null}
          </div>
          {ratio === null ? null : (
            <span
              className={cn(
                'text-xs',
                passes
                  ? 'text-muted-foreground'
                  : 'text-amber-700 dark:text-amber-400',
              )}
              data-contrast={passes ? 'pass' : 'fail'}
            >
              {passes
                ? t('studio.slates.kit.contrastOk', {
                    ratio: ratio.toFixed(1),
                  })
                : t('studio.slates.kit.contrastLow', {
                    ratio: ratio.toFixed(1),
                    need: TEXT_CONTRAST,
                  })}
            </span>
          )}
        </div>
      )}
    </Field>
  );
}

/** The sponsor logos in the order the sponsors block draws them. */
function Sponsors({
  kit,
  assets,
  artwork,
  named,
  onAdd,
  onUpload,
  onChange,
}: {
  kit: Kit;
  assets: Asset[] | null;
  artwork: Pictures;
  named: (hash: string) => string;
  onAdd: (hash: string) => void;
  onUpload: Upload;
  onChange: (sponsors: Kit['sponsors']) => void;
}) {
  const { t } = useTranslation();
  const ids = kit.sponsors.map((s) => s.asset);
  const { gap, grip } = useReorder(ids, (id, to) => {
    const rest = kit.sponsors.filter((s) => s.asset !== id);
    rest.splice(to, 0, kit.sponsors.find((s) => s.asset === id)!);
    onChange(rest);
  });
  const free = (assets ?? []).filter((a) => !ids.includes(a.hash));
  return (
    <Section
      title={t('studio.slates.kit.sponsors', {
        count: kit.sponsors.length,
        max: SPONSORS_MAX,
      })}
    >
      {kit.sponsors.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {t('studio.slates.kit.noSponsors')}
        </p>
      ) : (
        <ul
          className="max-h-80 divide-y overflow-y-auto rounded-md border"
          data-testid="kit-sponsors"
        >
          {kit.sponsors.map((sponsor, i) => {
            const url = artwork(sponsor.asset);
            const plate = plateOf(sponsor, kit.tone);
            return (
              <li
                key={sponsor.asset}
                data-row
                data-sponsor={sponsor.asset}
                className={cn(
                  'relative flex items-center gap-2 px-2 py-1 text-sm',
                  gap?.id === sponsor.asset && 'opacity-60',
                )}
              >
                <DropMark
                  gap={gap}
                  id={sponsor.asset}
                  index={i}
                  count={kit.sponsors.length}
                />
                <Grip id={sponsor.asset} grip={grip} />
                <span
                  className={cn(
                    'flex h-8 w-14 shrink-0 items-center justify-center rounded border p-0.5',
                    kit.tone === 'dark' ? 'bg-[#0f1218]' : 'bg-[#f3f1ec]',
                  )}
                >
                  {url ? (
                    <img
                      src={url}
                      alt=""
                      className="max-h-full max-w-full object-contain"
                    />
                  ) : null}
                </span>
                <span className="min-w-0 flex-1 truncate">
                  {named(sponsor.asset)}
                </span>
                {plate ? (
                  <span className="shrink-0 text-xs text-muted-foreground">
                    {t(
                      plate === 'card'
                        ? 'studio.slates.kit.card'
                        : 'studio.slates.kit.plate',
                    )}
                  </span>
                ) : null}
                <WithTooltip content={t('studio.slates.kit.removeSponsor')}>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon"
                    className="size-7 [&_svg]:size-3.5"
                    aria-label={t('studio.slates.kit.removeSponsor')}
                    onClick={() =>
                      onChange(
                        kit.sponsors.filter((s) => s.asset !== sponsor.asset),
                      )
                    }
                  >
                    <X />
                  </Button>
                </WithTooltip>
              </li>
            );
          })}
        </ul>
      )}
      {kit.sponsors.length < SPONSORS_MAX ? (
        <PicturePicker
          label={t('studio.slates.kit.addSponsor')}
          value={null}
          assets={free}
          artwork={artwork}
          kit={false}
          compact
          multiple
          testId="kit-add-sponsor"
          onChange={onAdd}
          onUpload={onUpload}
        />
      ) : null}
    </Section>
  );
}

/** A slate drawn whole at the width it is given. */
function Preview({
  slate,
  data,
  artwork,
}: {
  slate: Slate;
  data: SlateData;
  artwork: Pictures;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [scale, setScale] = useState(0);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const fit = () =>
      setScale(
        Math.min(
          el.clientWidth / CANVAS.w,
          (el.parentElement?.clientHeight ?? Infinity) / CANVAS.h,
        ),
      );
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  return (
    <div ref={box} className="w-full" data-testid="kit-preview">
      <div
        className="bc-monitor shadow-sm"
        style={{ width: CANVAS.w * scale, height: CANVAS.h * scale }}
      >
        {scale > 0 ? (
          <div
            className="bc-monitor-frame"
            style={{ transform: `scale(${scale})` }}
          >
            <div className="bc-screen">
              <SlateCanvas slate={slate} artwork={artwork} {...data} />
            </div>
          </div>
        ) : null}
      </div>
    </div>
  );
}
