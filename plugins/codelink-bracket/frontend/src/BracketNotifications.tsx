import { serverNow } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { isStaff } from '@broccoli/web-sdk/permissions';
import { Button, toast } from '@broccoli/web-sdk/ui';
import { Bell } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useMatch, useNavigate } from 'react-router';

import { useBracket } from './hooks/useBracket';
import { useGameNotifications } from './hooks/useGameNotifications';
import { useMyMatch } from './hooks/useMyMatch';
import {
  claimDesktopNotification,
  gameNotificationText,
  notificationPath,
  readStorage,
  writeStorage,
} from './lib/notifications';
import { MyMatchStrip } from './MyMatchStrip';

type Permission = NotificationPermission | 'unsupported';

function notificationPermission(): Permission {
  return typeof window !== 'undefined' &&
    window.isSecureContext &&
    'Notification' in window
    ? Notification.permission
    : 'unsupported';
}

/**
 * Mounted once in the contest layout, for players, not spectators: from before
 * their first match exists, so that its ranking opening is told too.
 */
export function BracketNotifications({ contestId }: { contestId?: number }) {
  const { user } = useAuth();
  const mine = useMyMatch(contestId);
  const { data: bracket } = useBracket(contestId, { enabled: !!user });
  const problem = useMatch('/contests/:contestId/problems/:problemId');
  if (!contestId || !user || !bracket) return null;
  if (!mine && !bracket.seeds.some((seed) => seed.user_id === user.id))
    return null;
  // The problem page can only say that the problem is not available, so the
  // player's way back to their match stands above it.
  const locked =
    problem !== null &&
    !bracket.problems_open &&
    !isStaff(user.permissions) &&
    !mine?.match.viewer_problem_ids.includes(Number(problem.params.problemId));
  return (
    <>
      <NotificationCenter
        key={`${contestId}:${user.id}`}
        contestId={contestId}
        viewerId={user.id}
      />
      {locked && mine && (
        <div className="mx-auto max-w-7xl px-4 py-2">
          <MyMatchStrip
            contestId={contestId}
            match={mine.match}
            side={mine.side}
          />
        </div>
      )}
    </>
  );
}

function NotificationCenter({
  contestId,
  viewerId,
}: {
  contestId: number;
  viewerId: number;
}) {
  const { t, locale } = useTranslation();
  const navigate = useNavigate();
  const preferenceKey = `codelink:desktop:${viewerId}`;
  const [permission, setPermission] = useState<Permission>(
    notificationPermission,
  );
  const [enabled, setEnabled] = useState(
    () => readStorage('localStorage', preferenceKey) === 'true',
  );
  const shown = useRef(new Set<string>());
  const [error, setError] = useState(false);

  useEffect(() => {
    const ids = shown.current;
    const refresh = () => {
      setPermission(notificationPermission());
      const saved = readStorage('localStorage', preferenceKey);
      if (saved !== null) setEnabled(saved === 'true');
    };
    window.addEventListener('focus', refresh);
    window.addEventListener('storage', refresh);
    return () => {
      window.removeEventListener('focus', refresh);
      window.removeEventListener('storage', refresh);
      ids.forEach((id) => toast.dismiss(id));
    };
  }, [preferenceKey]);

  const showDesktop = (
    title: string,
    body: string,
    tag: string,
    path = `/contests/${contestId}`,
  ) => {
    try {
      const notification = new Notification(title, {
        body,
        tag,
        requireInteraction: true,
      });
      notification.onclick = () => {
        window.focus();
        navigate(path);
        notification.close();
      };
      notification.onerror = () => setError(true);
    } catch {
      setError(true);
      setPermission(notificationPermission());
    }
  };

  const connected = useGameNotifications(
    contestId,
    viewerId,
    async (message, signal) => {
      const key = `codelink:${viewerId}:${contestId}:${message.key}`;
      const { title, body, action } = gameNotificationText(message, t, locale);
      const path = notificationPath(contestId, message);
      // What a match has open to do is one notice, replaced by the next one
      // and gone with the result: an older one leads nowhere.
      const task = `codelink:task:${contestId}:${message.matchId}`;
      const toastId = message.kind === 'ended' ? key : task;
      if (message.kind === 'ended') toast.dismiss(task);
      shown.current.add(toastId);
      toast.info(title, {
        id: toastId,
        description: body,
        duration:
          message.kind === 'ranking' && message.deadlineMs !== null
            ? Math.max(0, message.deadlineMs - serverNow())
            : Infinity,
        closeButton: true,
        style: { borderColor: 'var(--color-primary)', borderWidth: 2 },
        action: {
          label: action,
          onClick: () => navigate(path),
        },
      });
      if (!enabled || notificationPermission() !== 'granted') return;
      if (document.visibilityState === 'visible' && document.hasFocus()) return;
      try {
        if ((await claimDesktopNotification(key)) && !signal.aborted)
          showDesktop(title, body, key, path);
      } catch {
        setError(true);
      }
    },
  );

  const toggle = async () => {
    setError(false);
    if (enabled && permission === 'granted') {
      setEnabled(false);
      writeStorage('localStorage', preferenceKey, 'false');
      return;
    }
    try {
      const result = await Notification.requestPermission();
      setPermission(result);
      if (result === 'granted') {
        setEnabled(true);
        writeStorage('localStorage', preferenceKey, 'true');
      }
    } catch {
      setError(true);
    }
  };
  const active = enabled && permission === 'granted';
  const status =
    permission === 'unsupported'
      ? 'unsupported'
      : permission === 'denied'
        ? 'denied'
        : active
          ? 'enabled'
          : 'hint';

  return (
    <aside className="mx-auto flex max-w-7xl flex-wrap items-center gap-2 px-4 py-2 text-sm">
      <Bell className="h-4 w-4 shrink-0 text-primary" />
      <span className="text-muted-foreground">
        {t(`codelink-bracket.notifications.${status}`)}
      </span>
      {permission !== 'unsupported' && permission !== 'denied' && (
        <Button size="sm" variant="outline" onClick={() => void toggle()}>
          {t(`codelink-bracket.notifications.${active ? 'disable' : 'enable'}`)}
        </Button>
      )}
      {active && (
        <Button
          size="sm"
          variant="ghost"
          onClick={() => {
            setError(false);
            showDesktop(
              t('codelink-bracket.notifications.testTitle'),
              t('codelink-bracket.notifications.testBody'),
              `codelink:test:${viewerId}`,
            );
          }}
        >
          {t('codelink-bracket.notifications.test')}
        </Button>
      )}
      {!connected && (
        <span className="text-amber-700 dark:text-amber-300">
          {t('codelink-bracket.notifications.reconnecting')}
        </span>
      )}
      {error && (
        <span role="status" className="text-destructive">
          {t('codelink-bracket.notifications.error')}
        </span>
      )}
    </aside>
  );
}
