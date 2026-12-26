import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
} from '@broccoli/web-sdk/ui';
import type { ReactNode } from 'react';

import type { PrinterChoice } from '../lib/printers';

const ANY_PRINTER = '__any__';

/** Picks the printer jobs go to, or any of them when `allowAny`. */
export function PrinterSelect({
  choices,
  allowAny,
  label,
  value = '',
  className,
  children,
  onPick,
}: {
  choices: PrinterChoice[];
  allowAny?: boolean;
  label: string;
  /** The key of the picked printer, for a select that keeps its choice. */
  value?: string;
  className?: string;
  /** What the closed control shows. */
  children: ReactNode;
  /** Null for any printer. */
  onPick: (choice: PrinterChoice | null) => void;
}) {
  const { t } = useTranslation();
  return (
    <Select
      value={value}
      onValueChange={(key) =>
        onPick(choices.find((choice) => choice.key === key) ?? null)
      }
    >
      <SelectTrigger className={className} aria-label={label} title={label}>
        {children}
      </SelectTrigger>
      <SelectContent>
        {allowAny && (
          <SelectItem value={ANY_PRINTER}>
            {t('print.queue.action.clearPin')}
          </SelectItem>
        )}
        {choices.map((choice) => (
          <SelectItem key={choice.key} value={choice.key}>
            {choice.working
              ? choice.label
              : t('print.printer.notWorking', { printer: choice.label })}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}
