import type { ApiSchemas } from '@broccoli/web-sdk/api';
import { type I18nContextValue, pluginName } from '@broccoli/web-sdk/i18n';
import { closedByText } from '@broccoli/web-sdk/submission';

import type { MessageKey } from '@/lib/i18n/catalog';

export type ReadinessIssue = ApiSchemas['ReadinessIssue'];
type Provided = ApiSchemas['Provided'];

/** What no plugin providing a key reads as, by the kind of key. */
const NO_PROVIDER_TEXT: Record<Provided, MessageKey> = {
  contest_type: 'admin.readiness.noProvider.contest_type',
  problem_type: 'admin.readiness.noProvider.problem_type',
  checker_format: 'admin.readiness.noProvider.checker_format',
  language: 'admin.readiness.noProvider.language',
  checker_language: 'admin.readiness.noProvider.checker_language',
};

/**
 * One readiness issue in the user's language: what is missing or closed,
 * naming the plugin or key involved, so whoever sets the problem or runs the
 * contest knows what to fix.
 */
export function readinessIssueText(
  issue: ReadinessIssue,
  i18n: Pick<I18nContextValue, 't' | 'lookup'>,
): string {
  const { t, lookup } = i18n;
  switch (issue.code) {
    case 'no_test_cases':
      return t('admin.readiness.noTestCases');
    case 'no_provider':
      return t(NO_PROVIDER_TEXT[issue.provides], { key: issue.key });
    case 'plugin_closed':
      return closedByText(issue.closed_by, 'closed', i18n);
    case 'no_checker_source':
      return t('admin.readiness.noCheckerSource', { format: issue.format });
    case 'configs_unchecked':
      return t('admin.readiness.configsUnchecked', {
        plugin: pluginName(lookup, issue.plugin_id),
      });
    case 'no_problems':
      return t('admin.readiness.noProblems');
    case 'not_activated':
      return t('admin.readiness.notActivated');
    case 'no_participants':
      return t('admin.readiness.noParticipants');
  }
}
