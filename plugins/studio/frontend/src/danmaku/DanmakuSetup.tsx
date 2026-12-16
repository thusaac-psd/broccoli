import { useErrorMessage } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Label,
  QueryView,
  Switch,
  Timestamp,
  toast,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useId, useState } from 'react';

import { useStudioApi } from '../console/api.ts';
import type { Danmaku } from '../feed/types.ts';
import { Address } from '../setup/Address.tsx';
import { danmakuCommands } from '../setup/addresses.ts';
import { agentState } from './state.ts';
import { danmakuKey, useDanmaku } from './use-danmaku.ts';

/**
 * Bilibili danmaku on the setup page: a switch, off until someone turns it
 * on. Once on, how the agent stands and the inbox token it posts with.
 */
export function DanmakuSetup({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const query = useDanmaku(contestId);
  return (
    <section
      className="flex flex-col gap-3"
      aria-labelledby="studio-danmaku"
      data-testid="danmaku-setup"
    >
      <h2 id="studio-danmaku" className="sr-only">
        {t('studio.setup.danmaku.title')}
      </h2>
      <QueryView query={query}>
        {(danmaku) => (
          <>
            <OnOff contestId={contestId} danmaku={danmaku} />
            {danmaku.enabled ? (
              <>
                <AgentStrip danmaku={danmaku} />
                <Token contestId={contestId} danmaku={danmaku} />
              </>
            ) : null}
          </>
        )}
      </QueryView>
    </section>
  );
}

function OnOff({
  contestId,
  danmaku,
}: {
  contestId: number;
  danmaku: Danmaku;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const studio = useStudioApi(contestId);
  const queryClient = useQueryClient();
  const id = useId();
  const [confirm, confirmDialog] = useConfirmDialog();
  const change = useMutation({
    mutationFn: studio.setDanmaku,
    onSuccess: (saved: Danmaku) =>
      queryClient.setQueryData(danmakuKey(contestId), saved),
    onError: (error) =>
      toast.error(errorMessage(error, t('studio.setup.danmaku.saveFailed'))),
  });
  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-center gap-2">
        <Switch
          id={id}
          checked={danmaku.enabled}
          disabled={change.isPending}
          onCheckedChange={(next) =>
            next
              ? change.mutate(true)
              : confirm({
                  title: t('studio.setup.danmaku.offTitle'),
                  description: t('studio.setup.danmaku.offBody'),
                  confirmLabel: t('studio.setup.danmaku.offConfirm'),
                  destructive: true,
                  onConfirm: () => change.mutate(false),
                })
          }
          data-testid="danmaku-switch"
        />
        <Label htmlFor={id} className="text-sm font-semibold">
          {t('studio.setup.danmaku.switch')}
        </Label>
      </div>
      <p className="text-xs text-muted-foreground">
        {danmaku.enabled
          ? t('studio.setup.danmaku.onHint')
          : t('studio.setup.danmaku.offHint')}
      </p>
      {confirmDialog}
    </div>
  );
}

/** One strip: the agent, its room, when it was last heard. */
function AgentStrip({ danmaku }: { danmaku: Danmaku }) {
  const { t } = useTranslation();
  const state = agentState(danmaku);
  const cells = [
    {
      label: t('studio.setup.danmaku.agent'),
      value: t(`studio.danmaku.state.${state}`),
      testId: 'danmaku-agent',
    },
    {
      label: t('studio.setup.danmaku.room'),
      value: danmaku.agent?.room_id
        ? [danmaku.agent.room_id, danmaku.agent.anchor]
            .filter(Boolean)
            .join(' · ')
        : '—',
      testId: 'danmaku-room',
    },
    {
      label: t('studio.setup.danmaku.heard'),
      value:
        danmaku.seen_at_ms === null ? (
          '—'
        ) : (
          <Timestamp value={danmaku.seen_at_ms} format="time" />
        ),
      testId: 'danmaku-heard',
    },
  ];
  return (
    <div className="flex flex-col gap-2">
      <dl className="flex flex-wrap divide-x rounded-md border">
        {cells.map((cell) => (
          <div
            key={cell.testId}
            className="flex min-w-32 flex-col px-3 py-2"
            data-testid={cell.testId}
          >
            <dt className="text-xs text-muted-foreground">{cell.label}</dt>
            <dd className="text-lg font-semibold">{cell.value}</dd>
          </div>
        ))}
      </dl>
      {state === 'failing' && danmaku.agent?.error ? (
        <p className="text-sm text-destructive" role="alert">
          {danmaku.agent.error}
        </p>
      ) : state === 'lost' ? (
        <p className="text-sm text-destructive" role="alert">
          {t('studio.danmaku.lostHint')}
        </p>
      ) : null}
    </div>
  );
}

/** The inbox token: issued here, shown once, with the commands that set up
    the agent with it. */
function Token({
  contestId,
  danmaku,
}: {
  contestId: number;
  danmaku: Danmaku;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const studio = useStudioApi(contestId);
  const queryClient = useQueryClient();
  const [made, setMade] = useState<string | null>(null);
  const [confirm, confirmDialog] = useConfirmDialog();
  const issue = useMutation({
    mutationFn: studio.danmakuToken,
    onSuccess: ({ token }) => {
      setMade(token);
      void queryClient.invalidateQueries({ queryKey: danmakuKey(contestId) });
    },
    onError: (error) =>
      toast.error(errorMessage(error, t('studio.setup.danmaku.tokenFailed'))),
  });
  const commands = danmakuCommands(window.location.origin, contestId);
  return (
    <div className="flex flex-col items-start gap-2">
      <Button
        type="button"
        variant={danmaku.has_token ? 'outline' : 'default'}
        size="sm"
        disabled={issue.isPending}
        onClick={() =>
          danmaku.has_token
            ? confirm({
                title: t('studio.setup.danmaku.reissueTitle'),
                description: t('studio.setup.danmaku.reissueBody'),
                confirmLabel: t('studio.setup.danmaku.reissue'),
                destructive: true,
                onConfirm: () => issue.mutate(),
              })
            : issue.mutate()
        }
        data-testid="danmaku-token"
      >
        {danmaku.has_token
          ? t('studio.setup.danmaku.reissue')
          : t('studio.setup.danmaku.issue')}
      </Button>
      <p className="text-xs text-muted-foreground">
        {t('studio.setup.danmaku.tokenHint')}
      </p>
      {confirmDialog}
      <Dialog
        open={made !== null}
        onOpenChange={(open) => !open && setMade(null)}
      >
        <DialogContent className="max-w-2xl" data-testid="danmaku-made">
          <DialogHeader>
            <DialogTitle>{t('studio.setup.danmaku.madeTitle')}</DialogTitle>
            <DialogDescription>
              {t('studio.setup.danmaku.madeOnce')}
            </DialogDescription>
          </DialogHeader>
          <div className="flex flex-col gap-3">
            <Address
              label={t('studio.setup.danmaku.inboxToken')}
              value={made ?? ''}
            />
            <Address
              label={t('studio.setup.danmaku.init')}
              value={commands.init}
            />
            <p className="text-xs text-muted-foreground">
              {t('studio.setup.danmaku.initHint')}
            </p>
            <Address
              label={t('studio.setup.danmaku.install')}
              value={commands.install}
            />
            <Address
              label={t('studio.setup.danmaku.uninstall')}
              value={commands.uninstall}
            />
          </div>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              onClick={() => setMade(null)}
            >
              {t('studio.setup.made.done')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
