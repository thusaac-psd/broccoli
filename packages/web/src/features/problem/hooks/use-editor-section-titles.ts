import { useTranslation } from '@broccoli/web-sdk/i18n';

import type { EditorSection } from '@/features/problem/editor-sections';

/** Each problem editor section's title, as its heading and nav link read. */
export function useEditorSectionTitles(): Record<EditorSection, string> {
  const { t } = useTranslation();
  return {
    statement: t('admin.editor.statement'),
    attachments: t('admin.attachments.title'),
    tests: t('admin.testCases.title'),
    judging: t('admin.additionalFiles.title'),
    settings: t('admin.editor.settings'),
  };
}
