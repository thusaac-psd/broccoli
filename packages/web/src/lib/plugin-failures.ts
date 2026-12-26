import type { PluginFailure } from '@broccoli/web-sdk/plugin';

import { reportError } from '@/lib/telemetry';

/**
 * Logs what of a plugin's broke, as the page's own crashes are, naming the
 * plugin: the page around it still works, so nothing else tells operators.
 */
export function reportPluginFailure({
  pluginId,
  stage,
  component,
  error,
  componentStack,
}: PluginFailure) {
  const what =
    stage === 'load'
      ? `Plugin ${pluginId} did not load`
      : `Plugin ${pluginId}: ${component} crashed`;
  reportError({
    message: `${what}: ${error.message}`,
    stack: componentStack
      ? `${error.stack ?? ''}\n${componentStack}`
      : error.stack,
  });
}
