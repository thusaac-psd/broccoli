import { useQuery } from '@tanstack/react-query';
import {
  type ReactNode,
  useCallback,
  useEffect,
  useMemo,
  useState,
} from 'react';

import { useApiClient } from '@/api';
import { loadedData, useQueryState } from '@/hooks/query-state';
import { I18nContext } from '@/i18n/i18n-context';
import { pickLocale } from '@/i18n/locale';
import { formatMessage, type MessageParams } from '@/i18n/message';
import type { TranslationMap } from '@/i18n/types';

const EMPTY_TRANSLATIONS: TranslationMap = {};

/** localStorage key where the active locale is persisted. */
export const LOCALE_STORAGE_KEY = 'broccoli-locale';

interface I18nProviderProps {
  children: ReactNode;
  localeKey?: string;
  /** The locale every other one falls back to. */
  defaultLocale?: string;
  /**
   * Catalogs the app ships with, by locale: what the UI speaks before (and
   * without) the server. The translations the server serves override them.
   */
  embeddedCatalogs?: Record<string, TranslationMap>;
  /**
   * A locale the page speaks whatever the user picked or the browser
   * prefers, and never stores: a screen's own language (`screenLocale`).
   */
  locale?: string | null;
}

export function I18nProvider({
  children,
  localeKey = LOCALE_STORAGE_KEY,
  defaultLocale = 'en',
  embeddedCatalogs = {},
  locale: fixedLocale = null,
}: I18nProviderProps) {
  const apiClient = useApiClient();

  // The locale the user picked, and the browser's languages in its order
  // of preference. Both are read once mounted, so the first render matches
  // the prerendered page, which knows neither.
  const [chosen, setChosen] = useState<string | null>(null);
  const [preferred, setPreferred] = useState<readonly string[]>([]);

  useEffect(() => {
    setChosen(localStorage.getItem(localeKey));
    setPreferred(
      navigator.languages?.length ? navigator.languages : [navigator.language],
    );
  }, [localeKey]);

  // The bundled locales are offered before (and without) the server's list.
  const localesQuery = useQuery({
    queryKey: ['i18n', 'locales'],
    queryFn: async () => {
      const { data: pluginLocales = [] } = await apiClient.GET('/i18n/locales');
      const coreLocales = Object.keys(embeddedCatalogs);
      return Array.from(new Set([...coreLocales, ...pluginLocales]));
    },
  });

  const availableLocales = useMemo(
    () =>
      localesQuery.isSuccess
        ? localesQuery.data
        : Object.keys(embeddedCatalogs),
    [localesQuery.isSuccess, localesQuery.data, embeddedCatalogs],
  );

  // A pick wins; until there is one, the browser's languages decide.
  // A fixed locale wins over both.
  const locale = pickLocale(
    fixedLocale ?? chosen,
    preferred,
    availableLocales,
    defaultLocale,
  );

  // The document's language follows the UI's, so screen readers pronounce
  // the page in the right language and the browser offers the right
  // translation and hyphenation.
  useEffect(() => {
    document.documentElement.lang = locale;
  }, [locale]);

  const setLocale = useCallback(
    (newLocale: string) => {
      // Prevent invalid locales from being stored
      if (newLocale && newLocale !== 'undefined' && newLocale.length > 0) {
        setChosen(newLocale);
        if (typeof window !== 'undefined') {
          localStorage.setItem(localeKey, newLocale);
        }
      }
    },
    [localeKey],
  );

  // Plugin translations add to the bundled catalogs; until they first arrive,
  // or if they never can, the bundled text is shown, which is correct. A
  // failed refetch keeps the catalog it already has (TanStack Query keeps
  // `data` on a refetch error), so one 503 never strips a page of its plugin
  // text; a served catalog only changes when a pack is enabled or disabled,
  // so it is not refetched on focus.
  const pluginQuery = useQuery({
    queryKey: ['i18n', 'translations', locale],
    queryFn: async () => {
      const { data, error } = await apiClient.GET(
        '/i18n/translations/{locale}',
        { params: { path: { locale } } },
      );
      if (error) throw error;
      return data;
    },
    // Keep previous translations while loading new ones to prevent UI flickering
    placeholderData: (prev) => prev,
    staleTime: Infinity,
  });
  const pluginTranslations =
    loadedData(useQueryState(pluginQuery)) ?? EMPTY_TRANSLATIONS;
  const isLoading = pluginQuery.isLoading;

  // Default-locale plugin translations, used as a fallback so plugin keys
  // missing from the active locale render the default-locale string instead
  // of the raw key. Shares the query key shape above, so the cache is reused
  // when the user switches back to the default locale.
  const fallbackQuery = useQuery({
    queryKey: ['i18n', 'translations', defaultLocale],
    queryFn: async () => {
      const { data, error } = await apiClient.GET(
        '/i18n/translations/{locale}',
        { params: { path: { locale: defaultLocale } } },
      );
      if (error) throw error;
      return data;
    },
    enabled: locale !== defaultLocale,
    placeholderData: (prev) => prev,
    staleTime: Infinity,
  });
  const fallbackPluginTranslations =
    loadedData(useQueryState(fallbackQuery)) ?? EMPTY_TRANSLATIONS;

  const lookup = useCallback(
    (key: string, params?: MessageParams) => {
      const value =
        pluginTranslations[key] ??
        embeddedCatalogs[locale]?.[key] ??
        fallbackPluginTranslations[key] ??
        embeddedCatalogs[defaultLocale]?.[key];
      return value === undefined
        ? undefined
        : formatMessage(value, locale, params);
    },
    [
      locale,
      defaultLocale,
      pluginTranslations,
      fallbackPluginTranslations,
      embeddedCatalogs,
    ],
  );

  // A key no catalog has renders as itself, so a gap is visible.
  const t = useCallback(
    (key: string, params?: MessageParams) => lookup(key, params) ?? key,
    [lookup],
  );

  const value = useMemo(
    () => ({
      locale,
      setLocale,
      availableLocales,
      t,
      lookup,
      isLoading,
    }),
    [locale, setLocale, availableLocales, t, lookup, isLoading],
  );

  return <I18nContext value={value}>{children}</I18nContext>;
}
