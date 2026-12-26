import { useCallback, useRef, useState } from 'react';
import { toast } from 'sonner';

import { useErrorMessage } from '@/api/use-error-message';
import { useTranslation } from '@/i18n/hooks';

/**
 * Where a form submission stands. The user's input is kept in every state:
 * it is only cleared, or its dialog closed, by the caller once `submit`
 * reports success.
 */
export type SubmitState =
  | { status: 'editing' }
  | { status: 'submitting' }
  | { status: 'failed'; error: unknown };

const EDITING: SubmitState = { status: 'editing' };

/**
 * Thrown by a submission that did not succeed and has already told the user
 * how it ended (an unsettled send, a change they withdrew), so nothing more
 * is said about it.
 */
export class SubmitEnded extends Error {
  constructor() {
    super('the submission ended and was reported');
    this.name = 'SubmitEnded';
  }
}

export interface AsyncSubmitOptions {
  /**
   * The caller says what went wrong itself: it shows the `failed` state in
   * its form, or its action reports every failure. Without it, a failure is
   * shown as a toast.
   */
  silent?: boolean;
}

/**
 * Run a form submission at most once at a time.
 *
 * `submit(action, failure)` runs `action` and resolves to whether it
 * succeeded. A rejection is a failure: the state becomes `failed` with the
 * error and the caller keeps what the user typed, so they can retry. The
 * failure is reported here, whatever it was (a refusal, or a request that
 * got no answer), described by `useErrorMessage` with `failure` as what went
 * wrong, so `action` only throws. An action that already said how it ended
 * throws `SubmitEnded`; a caller that says what went wrong itself passes
 * `silent`. A `submit` while another is running is ignored and resolves to
 * false.
 */
export function useAsyncSubmit({ silent = false }: AsyncSubmitOptions = {}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const [state, setState] = useState<SubmitState>(EDITING);
  const running = useRef(false);

  const submit = useCallback(
    async (
      action: () => Promise<unknown>,
      failure?: string,
    ): Promise<boolean> => {
      if (running.current) return false;
      running.current = true;
      setState({ status: 'submitting' });
      try {
        await action();
        setState(EDITING);
        return true;
      } catch (error) {
        setState({ status: 'failed', error });
        if (!silent && !(error instanceof SubmitEnded)) {
          toast.error(errorMessage(error, failure ?? t('confirm.failed')));
        }
        return false;
      } finally {
        running.current = false;
      }
    },
    [errorMessage, silent, t],
  );

  const reset = useCallback(() => {
    if (!running.current) setState(EDITING);
  }, []);

  return {
    state,
    submitting: state.status === 'submitting',
    submit,
    reset,
  };
}

/**
 * A dialog whose form submits asynchronously: it closes only once the
 * submission succeeds, keeps the user's input when it fails, and cannot be
 * dismissed while a submission is running.
 *
 * Pass `open`/`onOpenChange` to control it from outside; otherwise it keeps
 * its own open state. Spread `open` and `onOpenChange` onto `<Dialog>`. A
 * failure is reported as `useAsyncSubmit` says.
 */
export function useAsyncDialog(
  controlled?: {
    open: boolean;
    onOpenChange: (open: boolean) => void;
  },
  options?: AsyncSubmitOptions,
) {
  const [localOpen, setLocalOpen] = useState(false);
  const open = controlled ? controlled.open : localOpen;
  const setOpen = controlled ? controlled.onOpenChange : setLocalOpen;
  const { state, submitting, submit: run, reset } = useAsyncSubmit(options);

  const onOpenChange = useCallback(
    (next: boolean) => {
      if (!next) {
        if (submitting) return;
        reset();
      }
      setOpen(next);
    },
    [reset, setOpen, submitting],
  );

  const submit = useCallback(
    async (
      action: () => Promise<unknown>,
      failure?: string,
    ): Promise<boolean> => {
      const succeeded = await run(action, failure);
      if (succeeded) setOpen(false);
      return succeeded;
    },
    [run, setOpen],
  );

  return { open, onOpenChange, state, submitting, submit };
}
