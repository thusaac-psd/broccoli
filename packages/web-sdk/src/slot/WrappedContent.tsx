import { Component, type ReactNode } from 'react';

interface WrappedContentProps {
  children: ReactNode;
  /** Takes each error the content throws, before it is thrown on. */
  thrown: WeakSet<object>;
}

/**
 * The content a slot's `wrap` components are given. What it throws is not
 * the wrapper's crash: it is noted in `thrown` and thrown on, so the slot's
 * boundaries leave it to the one around the slot.
 */
export class WrappedContent extends Component<
  WrappedContentProps,
  { caught: { error: unknown } | null }
> {
  state: { caught: { error: unknown } | null } = { caught: null };

  static getDerivedStateFromError(error: unknown) {
    return { caught: { error } };
  }

  render() {
    const { caught } = this.state;
    if (!caught) return this.props.children;
    if (isObject(caught.error)) this.props.thrown.add(caught.error);
    throw caught.error;
  }
}

/** Whether `error` is one the wrapped content threw. */
export function threwIt(thrown: WeakSet<object>, error: unknown): boolean {
  return isObject(error) && thrown.has(error);
}

function isObject(value: unknown): value is object {
  return typeof value === 'object' && value !== null;
}
