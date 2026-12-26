import {
  createContext,
  use,
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
} from 'react';

type Track = (form: string, dirty: boolean) => void;

/** Where the forms under it tell of edits they have not saved. */
export const UnsavedEditsContext = createContext<Track | null>(null);

/** Tells whatever can close this form whether it holds unsaved edits. */
export function useUnsavedEdits(dirty: boolean) {
  const track = use(UnsavedEditsContext);
  const form = useId();
  useEffect(() => {
    track?.(form, dirty);
    return () => track?.(form, false);
  }, [track, form, dirty]);
}

/**
 * Runs what asks for unsaved edits once the forms hold everything typed: a
 * number field commits when it loses the focus, which closing its form by a
 * key never takes. The request is state, so it renders together with that
 * commit, and its effect runs after the effects of the forms below it.
 */
export function useAfterTyping(): (run: () => void) => void {
  const [request, setRequest] = useState<{ run: () => void } | null>(null);
  useEffect(() => {
    request?.run();
  }, [request]);
  return useCallback((run) => {
    const active = document.activeElement;
    if (
      active instanceof HTMLInputElement ||
      active instanceof HTMLTextAreaElement
    ) {
      active.blur();
    }
    setRequest({ run });
  }, []);
}

/**
 * The forms that hold unsaved edits, for what closes them: `track` goes to
 * `UnsavedEditsContext` around them. `any` is asked inside `useAfterTyping`,
 * never while rendering.
 */
export function useUnsavedForms(): { track: Track; any: () => boolean } {
  const forms = useRef(new Set<string>());
  const track = useCallback<Track>((form, dirty) => {
    if (dirty) forms.current.add(form);
    else forms.current.delete(form);
  }, []);
  const any = useCallback(() => forms.current.size > 0, []);
  return { track, any };
}
