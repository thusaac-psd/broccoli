import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '@broccoli/web-sdk/ui';
import { useMemo } from 'react';

import type { Slate } from '../model.ts';
import type { SlateData } from '../SlateCanvas.tsx';
import type { SlateSource } from '../SlateScene.tsx';
import { SlateThumb } from '../SlateThumb.tsx';
import { instantiate, templateNameKey, TEMPLATES } from '../templates.ts';

/**
 * The shipped templates, each drawn with the contest's own data and brand
 * kit, so the picture is the slate "Use" makes. Using one hands its copy,
 * in the user's language, to `onUse`.
 */
export function TemplatePicker({
  data,
  source,
  onClose,
  onUse,
}: {
  data: SlateData | null;
  source: SlateSource;
  onClose: () => void;
  onUse: (name: string, slate: Slate) => void;
}) {
  const { t } = useTranslation();
  const made = useMemo(
    () =>
      TEMPLATES.flatMap((template) => {
        const slate = instantiate(template, t);
        return slate
          ? [{ id: template.id, name: t(templateNameKey(template)), slate }]
          : [];
      }),
    [t],
  );
  return (
    <Dialog open onOpenChange={(next) => next || onClose()}>
      <DialogContent className="max-w-5xl" data-testid="slate-templates">
        <DialogHeader>
          <DialogTitle>{t('studio.slates.templates.title')}</DialogTitle>
          <DialogDescription>
            {t('studio.slates.templates.description')}
          </DialogDescription>
        </DialogHeader>
        <ul className="grid grid-cols-2 gap-3 md:grid-cols-3">
          {made.map((template) => (
            <li key={template.id}>
              <button
                type="button"
                data-template={template.id}
                aria-label={t('studio.slates.templates.use', {
                  name: template.name,
                })}
                onClick={() => onUse(template.name, template.slate)}
                className="hover:bg-accent flex w-full flex-col gap-1.5 rounded-md border p-1.5 text-left text-sm transition-colors"
              >
                {data ? (
                  <SlateThumb
                    id={0}
                    version={0}
                    source={source}
                    data={data}
                    draft={template.slate}
                  />
                ) : null}
                <span className="truncate px-0.5">{template.name}</span>
              </button>
            </li>
          ))}
        </ul>
      </DialogContent>
    </Dialog>
  );
}
