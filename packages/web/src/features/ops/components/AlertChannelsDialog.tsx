import {
  API_LIMITS,
  type ApiSchemas,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import {
  Button,
  Checkbox,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  Input,
  Label,
  QueryView,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Skeleton,
  Switch,
  useConfirmDialog,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { useMutation, useQuery } from '@tanstack/react-query';
import { MessageSquareShare, Send, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { toast } from 'sonner';

import { localeLabel } from '@/lib/locale-label';

type Channel = ApiSchemas['AlertChannelResponse'];

const channelsKey = ['alert-channels'] as const;

/**
 * The WeCom group bots the server pushes alerts to, each set to the
 * operations alerts, the waiting questions or both: the operators' group
 * hears of a worker down, the judges' group of a question. For system
 * admins, since a webhook carries the bot's key.
 */
export function AlertChannelsButton() {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button variant="outline" size="sm" onClick={() => setOpen(true)}>
        <MessageSquareShare className="mr-1.5 h-4 w-4" aria-hidden />
        {t('ops.channels.button')}
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="max-w-2xl">
          <DialogHeader>
            <DialogTitle>{t('ops.channels.title')}</DialogTitle>
            <DialogDescription>
              {t('ops.channels.description')}
            </DialogDescription>
          </DialogHeader>
          {open && <Channels />}
        </DialogContent>
      </Dialog>
    </>
  );
}

function Channels() {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const channels = useQuery({
    queryKey: channelsKey,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/admin/alert-channels');
      if (error) throw error;
      return data;
    },
  });
  return (
    <div className="space-y-4">
      <QueryView
        query={channels}
        loading={<Skeleton className="h-16 w-full" />}
        isEmpty={(list) => list.length === 0}
        empty={
          <p className="rounded-md border px-3 py-2 text-sm text-muted-foreground">
            {t('ops.channels.empty')}
          </p>
        }
      >
        {(list) => (
          <ul className="max-h-[40vh] divide-y overflow-y-auto rounded-md border">
            {list.map((c) => (
              <ChannelRow key={c.id} channel={c} />
            ))}
          </ul>
        )}
      </QueryView>
      <AddChannel />
    </div>
  );
}

function ChannelRow({ channel }: { channel: Channel }) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const errorMessage = useErrorMessage();
  const [confirm, confirmDialog] = useConfirmDialog();
  const refresh = () => announceChange('alert-channels');

  const update = useMutation({
    mutationFn: async (body: ApiSchemas['UpdateAlertChannelRequest']) => {
      const { error } = await apiClient.PATCH('/admin/alert-channels/{id}', {
        params: { path: { id: channel.id } },
        body,
      });
      if (error) throw error;
    },
    onSuccess: refresh,
    onError: (e) => toast.error(errorMessage(e, t('ops.channels.saveFailed'))),
  });
  const test = useMutation({
    mutationFn: async () => {
      const { data, error } = await apiClient.POST(
        '/admin/alert-channels/{id}/test',
        { params: { path: { id: channel.id } } },
      );
      if (error) throw error;
      return data;
    },
    onSuccess: (result) => {
      if (result.delivered) toast.success(t('ops.channels.testSent'));
      else
        toast.error(t('ops.channels.testFailed'), {
          description: result.error ?? undefined,
        });
    },
    onError: (e) => toast.error(errorMessage(e, t('ops.channels.testFailed'))),
  });

  const topic = (
    id: string,
    label: string,
    checked: boolean,
    body: ApiSchemas['UpdateAlertChannelRequest'],
  ) => (
    <div className="flex items-center gap-1.5">
      <Switch
        id={id}
        checked={checked}
        disabled={update.isPending}
        onCheckedChange={() => update.mutate(body)}
      />
      <Label htmlFor={id} className="text-xs font-normal">
        {label}
      </Label>
    </div>
  );

  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-2 px-3 py-2">
      <div className="min-w-0 flex-1">
        <p className="truncate text-sm font-medium">{channel.name}</p>
        <p className="truncate text-xs text-muted-foreground">
          {channel.webhook} · {localeLabel(channel.locale)}
        </p>
      </div>
      {topic(
        `channel-${channel.id}-system`,
        t('ops.channels.topic.system'),
        channel.system_alerts,
        { system_alerts: !channel.system_alerts },
      )}
      {topic(
        `channel-${channel.id}-questions`,
        t('ops.channels.topic.questions'),
        channel.question_alerts,
        { question_alerts: !channel.question_alerts },
      )}
      <div className="flex items-center gap-1">
        <Button
          variant="ghost"
          size="sm"
          disabled={test.isPending}
          onClick={() => test.mutate()}
          aria-label={t('ops.channels.testFor', { name: channel.name })}
        >
          <Send className="mr-1 h-3.5 w-3.5" aria-hidden />
          {t('ops.channels.test')}
        </Button>
        <WithTooltip
          content={t('ops.channels.removeFor', { name: channel.name })}
        >
          <Button
            variant="ghost"
            size="sm"
            aria-label={t('ops.channels.removeFor', { name: channel.name })}
            onClick={() =>
              confirm({
                title: t('ops.channels.removeTitle', { name: channel.name }),
                confirmLabel: t('ops.channels.remove'),
                destructive: true,
                failureMessage: t('ops.channels.removeFailed'),
                onConfirm: async () => {
                  const { error } = await apiClient.DELETE(
                    '/admin/alert-channels/{id}',
                    { params: { path: { id: channel.id } } },
                  );
                  if (error) throw error;
                  await refresh();
                },
              })
            }
          >
            <Trash2 className="h-3.5 w-3.5" aria-hidden />
          </Button>
        </WithTooltip>
      </div>
      {confirmDialog}
    </li>
  );
}

function AddChannel() {
  const { t, locale, availableLocales } = useTranslation();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const errorMessage = useErrorMessage();
  const [name, setName] = useState('');
  const [webhook, setWebhook] = useState('');
  const [system, setSystem] = useState(true);
  const [questions, setQuestions] = useState(true);
  const [language, setLanguage] = useState(locale);

  const add = useMutation({
    mutationFn: async () => {
      const { error } = await apiClient.POST('/admin/alert-channels', {
        body: {
          name: name.trim(),
          webhook_url: webhook.trim(),
          system_alerts: system,
          question_alerts: questions,
          locale: language,
        },
      });
      if (error) throw error;
    },
    onSuccess: async () => {
      setName('');
      setWebhook('');
      await announceChange('alert-channels');
      toast.success(t('ops.channels.added'));
    },
    onError: (e) => toast.error(errorMessage(e, t('ops.channels.addFailed'))),
  });
  const ready =
    name.trim() !== '' && webhook.trim() !== '' && (system || questions);

  return (
    <form
      className="space-y-3 border-t pt-4"
      onSubmit={(e) => {
        e.preventDefault();
        if (ready) add.mutate();
      }}
    >
      <p className="text-sm font-semibold">{t('ops.channels.add')}</p>
      <div className="grid gap-3 sm:grid-cols-[1fr_2fr]">
        <div className="space-y-1">
          <Label htmlFor="channel-name">{t('ops.channels.name')}</Label>
          <Input
            id="channel-name"
            value={name}
            maxLength={API_LIMITS.alertChannelNameMaxChars}
            placeholder={t('ops.channels.namePlaceholder')}
            onChange={(e) => setName(e.target.value)}
          />
        </div>
        <div className="space-y-1">
          <Label htmlFor="channel-webhook">{t('ops.channels.webhook')}</Label>
          <Input
            id="channel-webhook"
            value={webhook}
            inputMode="url"
            placeholder={t('ops.channels.webhookPlaceholder')}
            onChange={(e) => setWebhook(e.target.value)}
          />
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-x-5 gap-y-2">
        <div className="flex items-center gap-1.5">
          <Checkbox
            id="channel-system"
            checked={system}
            onCheckedChange={(v) => setSystem(v === true)}
          />
          <Label htmlFor="channel-system" className="font-normal">
            {t('ops.channels.topic.system')}
          </Label>
        </div>
        <div className="flex items-center gap-1.5">
          <Checkbox
            id="channel-questions"
            checked={questions}
            onCheckedChange={(v) => setQuestions(v === true)}
          />
          <Label htmlFor="channel-questions" className="font-normal">
            {t('ops.channels.topic.questions')}
          </Label>
        </div>
        <Select value={language} onValueChange={setLanguage}>
          <SelectTrigger
            className="h-8 w-auto max-w-48"
            aria-label={t('ops.channels.language')}
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {availableLocales.map((loc) => (
              <SelectItem key={loc} value={loc}>
                {localeLabel(loc)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <Button
          type="submit"
          size="sm"
          className="ml-auto"
          disabled={!ready || add.isPending}
        >
          {t('ops.channels.addButton')}
        </Button>
      </div>
      <p className="text-xs text-muted-foreground">
        {t('ops.channels.networkHint')}
      </p>
    </form>
  );
}
