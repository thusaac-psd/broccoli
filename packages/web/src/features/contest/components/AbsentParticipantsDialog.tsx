import type { ApiSchemas } from '@broccoli/web-sdk/api';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  TABLE_HEAD_CELL,
  TABLE_HEAD_ROW,
} from '@broccoli/web-sdk/ui';

/** Who has not signed in, by room and seat, for whoever walks to them. */
export function AbsentParticipantsDialog({
  attendance,
  open,
  onOpenChange,
}: {
  attendance: ApiSchemas['ContestAttendance'];
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const { absent } = attendance;
  const more = attendance.absent_count - absent.length;
  const hasRooms = absent.some((p) => p.room);
  const hasSeats = absent.some((p) => p.seat);
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t('contests.absent.title')}</DialogTitle>
          <DialogDescription>
            {t('contests.absent.description', {
              time: format.dateTime(attendance.since),
            })}
          </DialogDescription>
        </DialogHeader>
        <div className="max-h-[60vh] overflow-auto rounded-lg border">
          <table className="w-full text-sm">
            <thead>
              <tr className={TABLE_HEAD_ROW}>
                {hasRooms && (
                  <th className={TABLE_HEAD_CELL}>
                    {t('contests.absent.room')}
                  </th>
                )}
                {hasSeats && (
                  <th className={TABLE_HEAD_CELL}>
                    {t('contests.absent.seat')}
                  </th>
                )}
                <th className={TABLE_HEAD_CELL}>
                  {t('contests.absent.contestant')}
                </th>
              </tr>
            </thead>
            <tbody className="divide-y">
              {absent.map((p) => (
                <tr key={p.user_id}>
                  {hasRooms && <td className="px-3 py-2">{p.room}</td>}
                  {hasSeats && (
                    <td className="px-3 py-2 font-medium">{p.seat}</td>
                  )}
                  <td className="px-3 py-2">
                    {p.display_name}
                    {p.display_name !== p.username && (
                      <span className="ml-2 text-muted-foreground">
                        {p.username}
                      </span>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {more > 0 && (
          <p className="text-sm text-muted-foreground">
            {t('contests.absent.more', { count: more })}
          </p>
        )}
      </DialogContent>
    </Dialog>
  );
}
