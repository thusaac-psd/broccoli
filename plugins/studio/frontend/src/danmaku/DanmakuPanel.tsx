import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, Timestamp } from '@broccoli/web-sdk/ui';

import type { Danmaku } from '../feed/types.ts';
import { agentState } from './state.ts';

/** A shot's danmaku, as the console reads it from a shot's params. */
export function chatOf(
  params: Record<string, unknown> | undefined,
): { msgId: string; name: string; text: string } | null {
  const chat = params?.chat;
  if (typeof chat !== 'object' || chat === null) return null;
  const { msg_id, name, text } = chat as Record<string, unknown>;
  return typeof text === 'string'
    ? {
        msgId: typeof msg_id === 'string' ? msg_id : '',
        name: typeof name === 'string' ? name : '',
        text,
      }
    : null;
}

/**
 * The console's danmaku: how the agent stands, the one on air with a way
 * to take it off, and what arrived, newest first, each readied in preview
 * with one click for the director to take.
 */
export function DanmakuPanel({
  danmaku,
  onAir,
  inPreview,
  onPick,
  onOff,
}: {
  danmaku: Danmaku;
  /** The danmaku on air now, if any. */
  onAir: { msgId: string; name: string; text: string } | null;
  /** The id of the danmaku in preview, if any. */
  inPreview: string | null;
  onPick: (msgId: string) => void;
  onOff: () => void;
}) {
  const { t } = useTranslation();
  const state = agentState(danmaku);
  return (
    <div className="flex min-h-0 flex-col gap-2" data-testid="danmaku-panel">
      <p
        className={
          state === 'live'
            ? 'text-xs text-muted-foreground'
            : 'text-xs text-destructive'
        }
        data-testid="danmaku-state"
      >
        {t(`studio.danmaku.state.${state}`)}
        {state === 'failing' && danmaku.agent?.error
          ? ` · ${danmaku.agent.error}`
          : null}
      </p>
      {onAir ? (
        <div
          className="flex items-center gap-2 rounded-md border border-red-600/60 px-3 py-2"
          data-testid="danmaku-on-air"
        >
          <div className="min-w-0 flex-1 text-sm">
            <span className="text-muted-foreground">{onAir.name}</span>{' '}
            <span className="font-medium">{onAir.text}</span>
          </div>
          <Button type="button" variant="outline" size="sm" onClick={onOff}>
            {t('studio.danmaku.off')}
          </Button>
        </div>
      ) : null}
      {danmaku.messages.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {t('studio.danmaku.none')}
        </p>
      ) : (
        <ul className="min-h-0 divide-y overflow-y-auto rounded-md border">
          {danmaku.messages.map((message) => {
            const readied = message.msg_id === inPreview;
            return (
              <li
                key={message.msg_id}
                className="flex items-center gap-2 px-3 py-2"
                data-testid="danmaku-message"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex items-baseline gap-2 text-xs text-muted-foreground">
                    <span className="truncate">{message.uname}</span>
                    <Timestamp value={message.received_at_ms} format="time" />
                  </div>
                  <div className="text-sm break-words">{message.text}</div>
                </div>
                <Button
                  type="button"
                  variant={readied ? 'secondary' : 'outline'}
                  size="sm"
                  disabled={readied}
                  onClick={() => onPick(message.msg_id)}
                  aria-label={t('studio.danmaku.toPreviewOf', {
                    name: message.uname,
                  })}
                >
                  {readied
                    ? t('studio.danmaku.inPreview')
                    : t('studio.danmaku.toPreview')}
                </Button>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
