import { useAuth } from '@broccoli/web-sdk/auth';
import { isStaff } from '@broccoli/web-sdk/permissions';
import { useState } from 'react';

/**
 * Picking two rows of a submission list to compare: a mode staff turn on,
 * holding at most two picks. A third pick replaces the older of the two, so
 * the latest two clicks are always what gets compared.
 */
export function useCompareSelection() {
  const { user } = useAuth();
  const allowed = !!user && isStaff(user.permissions);
  const [on, setOn] = useState(false);
  const active = allowed && on;
  const [picked, setPicked] = useState<readonly number[]>([]);

  const toggleRow = (id: number, checked: boolean) =>
    setPicked((prev) => {
      const rest = prev.filter((p) => p !== id);
      return checked ? [...rest, id].slice(-2) : rest;
    });

  return {
    allowed,
    active,
    /** Turning the mode off drops the picks. */
    toggle: () => {
      setOn((prev) => !prev);
      setPicked([]);
    },
    picked,
    remove: (id: number) => toggleRow(id, false),
    /** Props that make a `SubmissionsTable` pick rows while the mode is on. */
    tableSelection: active
      ? {
          selectable: true,
          selectedSubmissionIds: new Set(picked),
          onToggleSubmissionSelection: toggleRow,
        }
      : null,
  };
}

export type CompareSelection = ReturnType<typeof useCompareSelection>;
