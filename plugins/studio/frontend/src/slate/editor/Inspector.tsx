import { pluginName, useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Input,
  Label,
  NumberInput,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Textarea,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { type ReactNode, useId } from 'react';

import { LIMITS } from '../../contract.gen.ts';
import { type DeliveryFeed, feedName } from '../../feed/deliveries.ts';
import type { Pictures } from '../../feed/use-screen-feed.ts';
import type { FloorProps } from '../floor.ts';
import { type Kit, readableColour } from '../kit.ts';
import {
  type Align,
  type Block,
  CHARTS,
  CLOCK_MODES,
  CLOCK_STYLES,
  type Colour,
  type Fit,
  PATTERNS,
  RING_MINUTES,
  type Role,
  type Slate,
  SPONSOR_LAYOUTS,
  SPONSOR_SECONDS,
  TILE_SECONDS,
  type TypeSet,
  UNTILS,
} from '../model.ts';
import { readAisles } from './aisles.ts';
import type { Asset } from './api.ts';
import type { Rect } from './snap.ts';
import {
  DropTarget,
  type Upload,
  UploadStatus,
  UploadTile,
  useFilePicker,
  useUploads,
} from './uploads.tsx';

const POSITION = ['x', 'y', 'w', 'h'] as const;
const STATS = ['teams', 'problems', 'length'] as const;
const ROLES: Role[] = ['display', 'title', 'kicker', 'body', 'small'];
const ALIGNS: Align[] = ['start', 'center', 'end'];
const COLOURS: Colour[] = [
  'paper',
  'muted',
  'accent',
  'secondary',
  'white',
  'black',
];
/** How each colour role shows in the picker: the placeholder theme's,
    unless the kit sets it. */
const SWATCH: Record<Colour, string> = {
  paper: '#f3f1ec',
  muted: '#b4bac4',
  accent: '#d4a72c',
  secondary: '#8fb3e0',
  white: '#ffffff',
  black: '#000000',
};
const STEPS = [-2, -1, 0, 1, 2] as const;

/** A colour role as the slate draws it with `kit`. */
function swatch(colour: Colour, kit: Kit): string {
  if ((colour === 'accent' || colour === 'secondary') && kit[colour]) {
    return readableColour(kit, colour) ?? SWATCH.paper;
  }
  return SWATCH[colour];
}
const KIT_PICTURES = ['kit:logo', 'kit:wordmark', 'kit:background'] as const;

interface Props {
  block: Block | null;
  slate: Slate;
  assets: Asset[] | null;
  artwork: Pictures;
  /** The contest's kit, whose colours the accent and secondary swatches
      show. */
  kit: Kit;
  /** The rooms teams sit in, for a floor map's room. */
  rooms: string[];
  /** The contest's delivery feeds, for a floor map's deliveries; null
      until looked up. */
  deliveryFeeds: DeliveryFeed[] | null;
  onProps: (patch: Record<string, unknown>) => void;
  onPlace: (rect: Rect) => void;
  onBackground: (background: Slate['background']) => void;
  onUpload: Upload;
}

/**
 * What the chosen block is set to, every choice a pick from the theme's
 * roles, never a free font or colour; with nothing chosen, the slate's
 * background.
 */
export function Inspector({
  block,
  slate,
  assets,
  artwork,
  kit,
  rooms,
  deliveryFeeds,
  onProps,
  onPlace,
  onBackground,
  onUpload,
}: Props) {
  const { t } = useTranslation();
  if (!block) {
    const bg = slate.background;
    return (
      <div className="flex flex-col gap-3" data-testid="inspector-background">
        <h3 className="text-sm font-semibold">
          {t('studio.slates.editor.background')}
        </h3>
        <Segmented
          label={t('studio.slates.editor.backgroundSource')}
          value={bg.source}
          options={(['theme', 'kit', 'asset'] as const).map((value) => ({
            value,
            label: t(`studio.slates.editor.bg.${value}`),
          }))}
          onChange={(source) =>
            onBackground(
              source === 'asset'
                ? { ...bg, source, asset: bg.asset ?? assets?.[0]?.hash }
                : { source, fit: bg.fit },
            )
          }
        />
        {bg.source === 'asset' ? (
          <>
            <PicturePicker
              value={bg.asset ?? null}
              assets={assets}
              artwork={artwork}
              kit={false}
              onChange={(asset) => onBackground({ ...bg, asset })}
              onUpload={onUpload}
            />
            <FitField
              value={bg.fit}
              onChange={(fit) => onBackground({ ...bg, fit })}
            />
          </>
        ) : null}
      </div>
    );
  }

  const props = block.props as Record<string, unknown>;
  const typed = 'role' in props;
  return (
    <div className="flex flex-col gap-3" data-testid="inspector-block">
      <h3 className="text-sm font-semibold">
        {t(`studio.slates.editor.kinds.${block.kind}`)}
      </h3>
      <div className="grid grid-cols-2 gap-2">
        {POSITION.map((key) => (
          <Field key={key} label={t(`studio.slates.editor.position.${key}`)}>
            {(id) => (
              <NumberInput
                id={id}
                value={block[key]}
                integer
                min={key === 'w' || key === 'h' ? 8 : 0}
                max={key === 'x' || key === 'w' ? 1920 : 1080}
                onChange={(value) => {
                  if (value === undefined) return;
                  onPlace({
                    x: block.x,
                    y: block.y,
                    w: block.w,
                    h: block.h,
                    [key]: value,
                  });
                }}
              />
            )}
          </Field>
        ))}
      </div>

      {block.kind === 'text' ? (
        <Field label={t('studio.slates.editor.text')}>
          {(id) => (
            <Textarea
              id={id}
              value={block.props.text}
              maxLength={LIMITS.SLATE_TEXT_MAX}
              rows={3}
              onChange={(event) => onProps({ text: event.target.value })}
            />
          )}
        </Field>
      ) : null}
      {block.kind === 'text' ? (
        <SelectField
          label={t('studio.slates.editor.until')}
          value={block.props.until ?? 'always'}
          options={(['always', ...UNTILS] as const).map((value) => ({
            value,
            label: t(`studio.slates.editor.untils.${value}`),
          }))}
          onChange={(until) =>
            onProps({ until: until === 'always' ? undefined : until })
          }
        />
      ) : null}
      {block.kind === 'clock' ? (
        <>
          <SelectField
            label={t('studio.slates.editor.clockMode')}
            value={block.props.mode}
            options={CLOCK_MODES.map((value) => ({
              value,
              label: t(`studio.slates.editor.clock.${value}`),
            }))}
            onChange={(mode) => onProps({ mode })}
          />
          <SelectField
            label={t('studio.slates.editor.clockStyle')}
            value={block.props.style ?? 'digits'}
            options={CLOCK_STYLES.filter(
              // The time of day runs to no end, so it has no ring.
              (value) => value !== 'ring' || block.props.mode !== 'local',
            ).map((value) => ({
              value,
              label: t(`studio.slates.editor.clockStyles.${value}`),
            }))}
            onChange={(style) => onProps({ style })}
          />
          {block.props.style === 'ring' && block.props.mode === 'to_start' ? (
            <Field label={t('studio.slates.editor.ringSpan')}>
              {(id) => (
                <NumberInput
                  id={id}
                  value={block.props.span ?? RING_MINUTES.start}
                  integer
                  min={RING_MINUTES.min}
                  max={RING_MINUTES.max}
                  unit={t('studio.slates.editor.minutesUnit')}
                  onChange={(span) => span !== undefined && onProps({ span })}
                />
              )}
            </Field>
          ) : null}
          {block.props.style === 'ring' &&
          (block.props.mode === 'to_end' || block.props.mode === 'contest') ? (
            <p className="text-muted-foreground text-xs">
              {t('studio.slates.editor.ringNote')}
            </p>
          ) : null}
          {block.props.mode !== 'local' ? (
            <Field label={t('studio.slates.editor.clockAfter')}>
              {(id) => (
                <Input
                  id={id}
                  value={block.props.after ?? ''}
                  maxLength={LIMITS.SLATE_TEXT_MAX}
                  placeholder={t(
                    block.props.mode === 'to_start'
                      ? 'studio.slate.clock.underWay'
                      : 'studio.slate.clock.over',
                  )}
                  onChange={(event) =>
                    onProps({
                      after:
                        event.target.value.trim() === ''
                          ? undefined
                          : event.target.value,
                    })
                  }
                />
              )}
            </Field>
          ) : null}
        </>
      ) : null}
      {block.kind === 'stats' ? (
        <Field label={t('studio.slates.editor.statsItems')}>
          {() => (
            <div className="flex flex-wrap gap-1">
              {STATS.map((item) => {
                const on = block.props.items.includes(item);
                return (
                  <Button
                    key={item}
                    type="button"
                    size="sm"
                    variant={on ? 'default' : 'outline'}
                    aria-pressed={on}
                    disabled={on && block.props.items.length === 1}
                    onClick={() =>
                      onProps({
                        items: on
                          ? block.props.items.filter((i) => i !== item)
                          : (['teams', 'problems', 'length'] as const).filter(
                              (i) =>
                                i === item || block.props.items.includes(i),
                            ),
                      })
                    }
                  >
                    {t(`studio.slate.stats.${item}`)}
                  </Button>
                );
              })}
            </div>
          )}
        </Field>
      ) : null}
      {block.kind === 'image' ? (
        <>
          <PicturePicker
            value={block.props.asset}
            assets={assets}
            artwork={artwork}
            kit
            onChange={(asset) => onProps({ asset })}
            onUpload={onUpload}
          />
          <FitField
            value={block.props.fit}
            onChange={(fit) => onProps({ fit })}
          />
          <Field label={t('studio.slates.editor.opacity')}>
            {(id) => (
              <NumberInput
                id={id}
                value={block.props.opacity ?? 100}
                integer
                min={0}
                max={100}
                unit="%"
                onChange={(opacity) =>
                  opacity !== undefined && onProps({ opacity })
                }
              />
            )}
          </Field>
        </>
      ) : null}
      {block.kind === 'qr' ? (
        <Field label={t('studio.slates.editor.qrUrl')}>
          {(id) => (
            <Input
              id={id}
              value={block.props.url}
              maxLength={LIMITS.SLATE_URL_MAX}
              onChange={(event) => onProps({ url: event.target.value.trim() })}
            />
          )}
        </Field>
      ) : null}
      {block.kind === 'live' ? (
        <SelectField
          label={t('studio.slates.editor.liveFeed')}
          value={block.props.feed}
          options={(['top', 'ticker', 'bar'] as const).map((value) => ({
            value,
            label: t(`studio.slates.editor.live.${value}`),
          }))}
          onChange={(feed) => onProps({ feed })}
        />
      ) : null}
      {block.kind === 'sponsors' ? (
        <SelectField
          label={t('studio.slates.editor.sponsorLayout')}
          value={block.props.layout}
          options={SPONSOR_LAYOUTS.map((value) => ({
            value,
            label: t(`studio.slates.editor.sponsors.${value}`),
          }))}
          onChange={(layout) => onProps({ layout })}
        />
      ) : null}
      {block.kind === 'sponsors' && block.props.layout === 'rotate' ? (
        <Field label={t('studio.slates.editor.sponsorSeconds')}>
          {(id) => (
            <NumberInput
              id={id}
              value={block.props.seconds ?? SPONSOR_SECONDS.start}
              integer
              min={SPONSOR_SECONDS.min}
              max={SPONSOR_SECONDS.max}
              unit={t('studio.slates.editor.secondsUnit')}
              onChange={(seconds) =>
                seconds !== undefined && onProps({ seconds })
              }
            />
          )}
        </Field>
      ) : null}
      {block.kind === 'tiles' ? (
        <>
          <Field label={t('studio.slates.editor.tiles.seconds')}>
            {(id) => (
              <NumberInput
                id={id}
                value={block.props.seconds ?? TILE_SECONDS.start}
                integer
                min={TILE_SECONDS.min}
                max={TILE_SECONDS.max}
                unit={t('studio.slates.editor.secondsUnit')}
                onChange={(seconds) =>
                  seconds !== undefined && onProps({ seconds })
                }
              />
            )}
          </Field>
          <SelectField
            label={t('studio.slates.editor.tiles.topHold')}
            value={String(block.props.top_hold ?? 2)}
            options={[
              { value: '2', label: t('studio.slates.editor.tiles.twice') },
              { value: '1', label: t('studio.slates.editor.tiles.once') },
            ]}
            onChange={(hold) => onProps({ top_hold: hold === '1' ? 1 : 2 })}
          />
        </>
      ) : null}
      {block.kind === 'floor' ? (
        <FloorFields
          props={block.props}
          rooms={rooms}
          feeds={deliveryFeeds}
          onProps={onProps}
        />
      ) : null}
      {block.kind === 'chart' ? (
        <SelectField
          label={t('studio.slates.editor.chart')}
          value={block.props.chart}
          options={CHARTS.map((value) => ({
            value,
            label: t(`studio.slates.editor.charts.${value}`),
          }))}
          onChange={(chart) => onProps({ chart })}
        />
      ) : null}
      {block.kind === 'pattern' ? (
        <SelectField
          label={t('studio.slates.editor.pattern')}
          value={block.props.pattern}
          options={PATTERNS.map((value) => ({
            value,
            label: t(`studio.slates.editor.patterns.${value}`),
          }))}
          onChange={(pattern) => onProps({ pattern })}
        />
      ) : null}
      {typed ? (
        <TypeFields set={block.props as TypeSet} kit={kit} onProps={onProps} />
      ) : null}
    </div>
  );
}

function TypeFields({
  set,
  kit,
  onProps,
}: {
  set: TypeSet;
  kit: Kit;
  onProps: (patch: Record<string, unknown>) => void;
}) {
  const { t } = useTranslation();
  return (
    <>
      <SelectField
        label={t('studio.slates.editor.role')}
        value={set.role}
        options={ROLES.map((value) => ({
          value,
          label: t(`studio.slates.editor.roles.${value}`),
        }))}
        onChange={(role) => onProps({ role })}
      />
      <Segmented
        label={t('studio.slates.editor.size')}
        value={String(set.step ?? 0)}
        options={STEPS.map((step) => ({
          value: String(step),
          label: step > 0 ? `+${step}` : String(step),
        }))}
        onChange={(step) => onProps({ step: Number(step) })}
      />
      <div className="flex flex-col gap-3">
        <Segmented
          label={t('studio.slates.editor.alignLabel')}
          value={set.align}
          options={ALIGNS.map((value) => ({
            value,
            label: t(`studio.slates.editor.aligns.${value}`),
          }))}
          onChange={(align) => onProps({ align })}
        />
        <Segmented
          label={t('studio.slates.editor.weight')}
          value={set.weight}
          options={(['regular', 'bold'] as const).map((value) => ({
            value,
            label: t(`studio.slates.editor.weights.${value}`),
          }))}
          onChange={(weight) => onProps({ weight })}
        />
      </div>
      <Field label={t('studio.slates.editor.colour')}>
        {() => (
          <div
            className="flex flex-wrap gap-1.5"
            role="radiogroup"
            aria-label={t('studio.slates.editor.colour')}
          >
            {COLOURS.map((colour) => (
              <button
                key={colour}
                type="button"
                role="radio"
                aria-checked={set.colour === colour}
                title={t(`studio.slates.editor.colours.${colour}`)}
                aria-label={t(`studio.slates.editor.colours.${colour}`)}
                data-colour={colour}
                onClick={() => onProps({ colour })}
                className={cn(
                  'size-7 rounded-full border',
                  set.colour === colour
                    ? 'ring-2 ring-sky-500 ring-offset-2 ring-offset-background'
                    : '',
                )}
                style={{ background: swatch(colour, kit) }}
              />
            ))}
          </div>
        )}
      </Field>
    </>
  );
}

export function PicturePicker({
  value,
  assets,
  artwork,
  kit,
  label,
  onChange,
  onClear,
  onUpload,
  compact = false,
  multiple = false,
  testId,
}: {
  value: string | null;
  assets: Asset[] | null;
  artwork: Pictures;
  kit: boolean;
  /** The field's name; "Picture" when left out. */
  label?: string;
  /** A picture picked, or one just uploaded here. */
  onChange: (asset: string) => void;
  /** Offers to leave the field empty. */
  onClear?: () => void;
  onUpload: Upload;
  /** Small tiles and no upload hint, for a panel of several pickers that
      says it once. */
  compact?: boolean;
  /** Takes several pictures at once, each passed to `onChange`. */
  multiple?: boolean;
  testId?: string;
}) {
  const { t } = useTranslation();
  const name = label ?? t('studio.slates.editor.picture');
  const uploads = useUploads(onUpload, (asset) => onChange(asset.hash));
  const picker = useFilePicker(uploads.start, multiple);
  return (
    <Field
      label={name}
      action={
        onClear && value ? (
          <Button
            type="button"
            size="sm"
            variant="ghost"
            className="h-5 px-1.5 text-xs"
            onClick={onClear}
          >
            {t('studio.slates.kit.clear')}
          </Button>
        ) : null
      }
    >
      {() => (
        <DropTarget
          onFiles={uploads.start}
          className="flex flex-col gap-2"
          testId={testId}
        >
          {kit ? (
            <div className="flex flex-wrap gap-1">
              {KIT_PICTURES.map((slot) => (
                <Button
                  key={slot}
                  type="button"
                  size="sm"
                  variant={value === slot ? 'default' : 'outline'}
                  aria-pressed={value === slot}
                  onClick={() => onChange(slot)}
                >
                  {t(`studio.slates.editor.kit.${slot.slice(4)}`)}
                </Button>
              ))}
            </div>
          ) : null}
          <div
            className={cn(
              'grid gap-1 overflow-y-auto',
              compact ? 'max-h-32 grid-cols-6' : 'max-h-48 grid-cols-4',
            )}
          >
            <UploadTile onClick={picker.open} busy={uploads.busy} />
            <div className="contents" role="radiogroup" aria-label={name}>
              {(assets ?? []).map((asset) => {
                const url = artwork(asset.hash);
                return (
                  <WithTooltip key={asset.hash} content={asset.name}>
                    <button
                      type="button"
                      role="radio"
                      aria-checked={value === asset.hash}
                      aria-label={asset.name}
                      onClick={() => onChange(asset.hash)}
                      className={cn(
                        'aspect-square overflow-hidden rounded border bg-muted',
                        value === asset.hash && 'ring-2 ring-sky-500',
                      )}
                    >
                      {url ? (
                        <img
                          src={url}
                          alt=""
                          className="size-full object-contain"
                        />
                      ) : null}
                    </button>
                  </WithTooltip>
                );
              })}
            </div>
          </div>
          {picker.input}
          <UploadStatus uploads={uploads} />
          {compact ? null : (
            <span className="text-xs text-muted-foreground">
              {t('studio.slates.editor.uploadHint')}
            </span>
          )}
        </DropTarget>
      )}
    </Field>
  );
}

function FitField({
  value,
  onChange,
}: {
  value: Fit;
  onChange: (fit: Fit) => void;
}) {
  const { t } = useTranslation();
  return (
    <Segmented
      label={t('studio.slates.editor.fit')}
      value={value}
      options={(['cover', 'contain'] as const).map((fit) => ({
        value: fit,
        label: t(`studio.slates.editor.fits.${fit}`),
      }))}
      onChange={onChange}
    />
  );
}

/** A floor map's layout: a room, its rows, columns and aisles by number,
    or a grid pasted from the lab's spreadsheet. */
function FloorFields({
  props,
  rooms,
  feeds,
  onProps,
}: {
  props: FloorProps;
  rooms: string[];
  feeds: DeliveryFeed[] | null;
  onProps: (patch: Record<string, unknown>) => void;
}) {
  const { t, lookup } = useTranslation();
  const chosen = props.deliveries ?? '';
  // One room by rows and columns: the desk is a row and column of it.
  const oneRoom = props.room !== '' || rooms.length <= 1;
  const pasted = props.grid.trim() !== '';
  const every = '\u0000every';
  return (
    <>
      <SelectField
        label={t('studio.slates.editor.floor.room')}
        value={props.room === '' ? every : props.room}
        options={[
          { value: every, label: t('studio.slates.editor.floor.everyRoom') },
          ...[...new Set([...rooms, props.room])]
            .filter((room) => room !== '')
            .map((room) => ({ value: room, label: room })),
        ]}
        onChange={(room) => onProps({ room: room === every ? '' : room })}
      />
      {props.room === '' && rooms.length > 1 ? (
        <p className="text-muted-foreground text-xs">
          {t('studio.slates.editor.floor.oneRoom')}
        </p>
      ) : null}
      {pasted ? null : (
        <div className="grid grid-cols-2 gap-2">
          <Field label={t('studio.slates.editor.floor.rows')}>
            {(id) => (
              <NumberInput
                id={id}
                value={props.rows}
                integer
                min={0}
                max={60}
                onChange={(rows) => rows !== undefined && onProps({ rows })}
              />
            )}
          </Field>
          <Field label={t('studio.slates.editor.floor.cols')}>
            {(id) => (
              <NumberInput
                id={id}
                value={props.cols}
                integer
                min={0}
                max={60}
                onChange={(cols) => cols !== undefined && onProps({ cols })}
              />
            )}
          </Field>
        </div>
      )}
      {pasted ? null : (
        <Field label={t('studio.slates.editor.floor.aisles')}>
          {(id) => (
            <Input
              id={id}
              key={String(props.aisles)}
              defaultValue={String(props.aisles)}
              placeholder={t('studio.slates.editor.floor.aislesExample')}
              onBlur={(event) =>
                onProps({ aisles: readAisles(event.target.value) })
              }
            />
          )}
        </Field>
      )}
      <p className="text-muted-foreground text-xs">
        {t('studio.slates.editor.floor.order')}
      </p>
      <Field label={t('studio.slates.editor.floor.grid')}>
        {(id) => (
          <Textarea
            id={id}
            value={props.grid}
            rows={4}
            maxLength={16_000}
            className="font-mono text-xs"
            placeholder={t('studio.slates.editor.floor.gridExample')}
            onChange={(event) => onProps({ grid: event.target.value })}
          />
        )}
      </Field>
      <p className="text-muted-foreground text-xs">
        {t('studio.slates.editor.floor.gridHelp')}
      </p>
      {feeds === null ? null : feeds.length === 0 && chosen === '' ? (
        <p className="text-muted-foreground text-xs" data-note="no-deliveries">
          {t('studio.slates.editor.floor.noDeliveries')}
        </p>
      ) : (
        <SelectField
          label={t('studio.slates.editor.floor.deliveries')}
          value={chosen === '' ? OFF : chosen}
          options={[
            { value: OFF, label: t('studio.slates.editor.floor.off') },
            ...feeds.map((feed) => ({
              value: feed.plugin_id,
              label: feedName(lookup, feed),
            })),
            // A choice the contest no longer serves stays shown, so it can
            // be turned off.
            ...(chosen !== '' && !feeds.some((f) => f.plugin_id === chosen)
              ? [
                  {
                    value: chosen,
                    label: t('studio.slates.editor.floor.goneDeliveries', {
                      name: pluginName(lookup, chosen),
                    }),
                  },
                ]
              : []),
          ]}
          onChange={(value) =>
            onProps({ deliveries: value === OFF ? '' : value })
          }
        />
      )}
      {chosen !== '' && !pasted && oneRoom ? (
        <div className="grid grid-cols-2 gap-2">
          <Field label={t('studio.slates.editor.floor.deskRow')}>
            {(id) => (
              <NumberInput
                id={id}
                value={props.desk_row ?? 0}
                integer
                min={0}
                max={60}
                onChange={(row) =>
                  row !== undefined && onProps({ desk_row: row })
                }
              />
            )}
          </Field>
          <Field label={t('studio.slates.editor.floor.deskCol')}>
            {(id) => (
              <NumberInput
                id={id}
                value={props.desk_col ?? 0}
                integer
                min={0}
                max={60}
                onChange={(col) =>
                  col !== undefined && onProps({ desk_col: col })
                }
              />
            )}
          </Field>
        </div>
      ) : null}
      {chosen !== '' ? (
        <p className="text-muted-foreground text-xs">
          {pasted
            ? t('studio.slates.editor.floor.deskGrid')
            : oneRoom
              ? t('studio.slates.editor.floor.deskHelp')
              : t('studio.slates.editor.floor.deskOneRoom')}
        </p>
      ) : null}
    </>
  );
}

/** The deliveries option that draws none: no plugin id has a space. */
const OFF = 'off ';

export function Field({
  label,
  action,
  children,
}: {
  label: string;
  /** A small control on the label's line, such as Clear. */
  action?: ReactNode;
  children: (id: string) => ReactNode;
}) {
  const id = useId();
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <div className="flex min-h-5 items-center justify-between gap-2">
        <Label htmlFor={id} className="text-xs">
          {label}
        </Label>
        {action}
      </div>
      {children(id)}
    </div>
  );
}

function SelectField<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
}) {
  return (
    <Field label={label}>
      {(id) => (
        <Select value={value} onValueChange={(next) => onChange(next as T)}>
          <SelectTrigger id={id} className="h-8">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {options.map((option) => (
              <SelectItem key={option.value} value={option.value}>
                {option.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </Field>
  );
}

export function Segmented<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
}) {
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <span className="text-xs font-medium leading-none">{label}</span>
      <div className="flex" role="radiogroup" aria-label={label}>
        {options.map((option, i) => (
          <button
            key={option.value}
            type="button"
            role="radio"
            aria-checked={value === option.value}
            onClick={() => onChange(option.value)}
            className={cn(
              'h-8 min-w-0 flex-1 truncate whitespace-nowrap border px-2 text-sm transition-colors',
              i > 0 && '-ml-px',
              i === 0 && 'rounded-l-md',
              i === options.length - 1 && 'rounded-r-md',
              value === option.value
                ? 'z-10 border-sky-600 bg-sky-600/10'
                : 'hover:bg-accent',
            )}
          >
            {option.label}
          </button>
        ))}
      </div>
    </div>
  );
}
