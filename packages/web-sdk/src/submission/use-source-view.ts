import { useCallback, useEffect, useState } from 'react';

import {
  alignFormatted,
  expandMacros,
  formatterFile,
  identityView,
  REVIEW_STYLE,
  type SourceView,
  sourceViews,
  type ViewedSource,
} from '@/submission/source-view';

type ClangFormat = typeof import('@wasm-fmt/clang-format/vite');

let loading: Promise<ClangFormat> | null = null;

/**
 * clang-format, compiled to WebAssembly and bundled with the app, so it runs
 * in the reviewer's browser on a closed network. Loaded on first use; a
 * failed load is tried again next time.
 */
function clangFormat(): Promise<ClangFormat> {
  loading ??= import('@wasm-fmt/clang-format/vite')
    .then(async (module) => {
      await module.default();
      return module;
    })
    .catch((error: unknown) => {
      loading = null;
      throw error;
    });
  return loading;
}

export interface SourceViewResult {
  view: ViewedSource;
  /** False while the view is computed, or when it could not be. */
  ready: boolean;
  /** The view could not be made; `view` shows the source as submitted. */
  failed: boolean;
}

/** `input` formatted, or as it is if clang-format changes more than whitespace. */
async function formatView(
  input: ViewedSource,
  language: string,
): Promise<ViewedSource | null> {
  const file = formatterFile(language);
  if (!file) return null;
  const { format } = await clangFormat();
  return alignFormatted(input, format(input.text, file, REVIEW_STYLE));
}

async function computeView(
  source: string,
  language: string,
  view: SourceView,
): Promise<ViewedSource | null> {
  switch (view) {
    case 'original':
      return identityView(source);
    case 'formatted':
      return formatView(identityView(source), language);
    case 'expanded': {
      const expanded = expandMacros(source);
      return (
        (await formatView(expanded, language).catch(() => null)) ?? expanded
      );
    }
    default:
      return view satisfies never;
  }
}

/**
 * A submission's source in the chosen view. Until the view is ready, and if
 * it cannot be made, the source shows as submitted.
 */
export function useSourceView(
  source: string,
  language: string,
  view: SourceView,
): SourceViewResult {
  const effective = sourceViews(language).includes(view) ? view : 'original';
  const [result, setResult] = useState<{
    key: string;
    view: ViewedSource | null;
  } | null>(null);
  const key = `${effective}\u0000${language}\u0000${source}`;

  useEffect(() => {
    if (effective === 'original') return;
    let live = true;
    computeView(source, language, effective).then(
      (done) => live && setResult({ key, view: done }),
      () => live && setResult({ key, view: null }),
    );
    return () => {
      live = false;
    };
  }, [key, source, language, effective]);

  if (effective === 'original') {
    return { view: identityView(source), ready: true, failed: false };
  }
  if (result?.key !== key) {
    return { view: identityView(source), ready: false, failed: false };
  }
  return result.view
    ? { view: result.view, ready: true, failed: false }
    : { view: identityView(source), ready: true, failed: true };
}

const STORAGE_KEY = 'broccoli.sourceView';
const VIEWS: readonly SourceView[] = ['original', 'formatted', 'expanded'];

function storedView(): SourceView {
  try {
    const stored = localStorage.getItem(STORAGE_KEY);
    if (VIEWS.includes(stored as SourceView)) return stored as SourceView;
  } catch {
    // Storage blocked: the default stands.
  }
  return 'formatted';
}

/**
 * The view a reviewer last picked, remembered in this browser. Formatted by
 * default: a review reads code, not its author's layout.
 */
export function useSourceViewPreference(): [
  SourceView,
  (view: SourceView) => void,
] {
  const [view, setView] = useState<SourceView>(storedView);
  const choose = useCallback((next: SourceView) => {
    setView(next);
    try {
      localStorage.setItem(STORAGE_KEY, next);
    } catch {
      // Storage blocked: the choice lasts for this page.
    }
  }, []);
  return [view, choose];
}

/** The views every one of `languages` offers. */
export function commonSourceViews(languages: string[]): SourceView[] {
  return VIEWS.filter((view) =>
    languages.every((language) => sourceViews(language).includes(view)),
  );
}
