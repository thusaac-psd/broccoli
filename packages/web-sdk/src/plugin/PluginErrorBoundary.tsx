import { Component, type ErrorInfo, type ReactNode, use } from 'react';

import { PluginRegistryContext } from '@/plugin/registry/plugin-registry-context';

interface PluginErrorBoundaryProps {
  pluginName: string;
  componentName: string;
  children: ReactNode;
  /**
   * What shows in place of a component that threw: nothing by default. A
   * function is given what renders the component again.
   */
  fallback?: ReactNode | ((retry: () => void) => ReactNode);
  /** A change of this renders a component that threw again. */
  resetKey?: string;
  /** Errors to leave to the boundary above, which knows how to recover. */
  passOn?: (error: unknown) => boolean;
}

/**
 * Contains a plugin component that throws, and tells the host app about it
 * (`onPluginFailure` of the registry provider).
 */
export function PluginErrorBoundary(props: PluginErrorBoundaryProps) {
  const report = use(PluginRegistryContext)?.reportFailure;
  const { pluginName, componentName } = props;
  return (
    <Boundary
      {...props}
      onError={(error, info) =>
        report?.({
          pluginId: pluginName,
          stage: 'render',
          component: componentName,
          error,
          componentStack: info.componentStack ?? undefined,
        })
      }
    />
  );
}

interface BoundaryProps extends PluginErrorBoundaryProps {
  onError: (error: Error, info: ErrorInfo) => void;
}

interface BoundaryState {
  thrown: { error: unknown } | null;
}

class Boundary extends Component<BoundaryProps, BoundaryState> {
  state: BoundaryState = { thrown: null };

  static getDerivedStateFromError(error: unknown): BoundaryState {
    return { thrown: { error } };
  }

  componentDidCatch(error: unknown, info: ErrorInfo) {
    console.error(
      `[${this.props.pluginName}] component error in ${this.props.componentName}:`,
      error,
      info,
    );
    this.props.onError(
      error instanceof Error ? error : new Error(String(error)),
      info,
    );
  }

  componentDidUpdate(previous: BoundaryProps) {
    if (this.state.thrown && previous.resetKey !== this.props.resetKey) {
      this.retry();
    }
  }

  retry = () => this.setState({ thrown: null });

  render() {
    const { thrown } = this.state;
    if (!thrown) return this.props.children;
    const { error } = thrown;
    if (this.props.passOn?.(error)) throw error;
    const { fallback } = this.props;
    return typeof fallback === 'function' ? fallback(this.retry) : fallback;
  }
}
