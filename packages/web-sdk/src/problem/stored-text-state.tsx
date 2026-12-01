import { useTranslation } from '@/i18n';
import { type StoredText, storedTextStateKey } from '@/problem/stored-text';

/** Says why a stored body shows no text; renders nothing for a text body. */
export function StoredTextState({ body }: { body: StoredText }) {
  const { t } = useTranslation();
  const key = storedTextStateKey(body);
  if (key === null) return null;
  return <p className="text-sm text-muted-foreground">{t(key)}</p>;
}
