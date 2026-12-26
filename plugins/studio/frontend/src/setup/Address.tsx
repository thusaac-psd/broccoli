import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, Input, Label, toast } from '@broccoli/web-sdk/ui';
import { copyText } from '@broccoli/web-sdk/utils';
import { Check, Copy } from 'lucide-react';
import { useId, useState } from 'react';

/** A labelled read-only value with a copy button: an address, a key, a command. */
export function Address({ label, value }: { label: string; value: string }) {
  const { t } = useTranslation();
  const id = useId();
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    if (await copyText(value)) {
      setCopied(true);
      return;
    }
    // A browser that refuses the copy: the field selects its text, ready to
    // copy by hand.
    const field = document.getElementById(id) as HTMLInputElement | null;
    field?.select();
    toast.info(t('studio.setup.copyByHand'));
  };
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <Label htmlFor={id} className="text-xs">
        {label}
      </Label>
      <div className="flex gap-1.5">
        <Input
          id={id}
          readOnly
          value={value}
          className="font-mono text-xs"
          onFocus={(event) => event.target.select()}
        />
        <Button
          type="button"
          variant="outline"
          size="icon"
          aria-label={t('studio.setup.copy', { what: label })}
          onClick={() => void copy()}
        >
          {copied ? <Check /> : <Copy />}
        </Button>
      </div>
    </div>
  );
}
