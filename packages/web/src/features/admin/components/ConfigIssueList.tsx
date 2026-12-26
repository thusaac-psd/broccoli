import { type ApiSchemas, useApiClient } from '@broccoli/web-sdk/api';
import {
  pluginKeys,
  pluginName,
  usePluginText,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import { ShowMoreList } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';

import type { JsonSchema } from '@/components/config/types';
import { useFieldName } from '@/components/config/use-field-name';
import { useFieldProblemText } from '@/components/config/use-field-problem-text';
import { serverProblem } from '@/components/config/utils';

type IncompatibleConfig = ApiSchemas['IncompatibleConfig'];

/** The show-more button inside a notice: in the notice's own colour. */
export const SHOW_MORE = 'h-7 px-2 text-xs';

/**
 * Whose config issues a list shows: a problem's; a contest's, which names
 * each of its problems by its label there; or a plugin's, across the site,
 * which names every contest and problem.
 */
export type ConfigIssuesOf = 'problem' | 'contest' | 'plugin';

/** Names a problem by its title, which an issue carries only the id of. */
function useProblemTitle(problemId: number | null) {
  const apiClient = useApiClient();
  const titleQuery = useQuery({
    queryKey: ['problem', problemId, 'picker-label', null],
    enabled: problemId !== null,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/problems/{id}', {
        params: { path: { id: problemId! } },
      });
      if (error) throw error;
      return { value: data.id, label: data.title, detail: `#${data.id}` };
    },
  });
  // Its id names it until, or unless, the title loads.
  return titleQuery.isSuccess ? titleQuery.data.label : `#${problemId}`;
}

/** What a config is set on, as the list's reader knows it. */
function ConfigPlace({
  issue,
  of,
  config,
}: {
  issue: IncompatibleConfig;
  of: ConfigIssuesOf;
  config: string;
}) {
  const { t } = useTranslation();
  const problemTitle = useProblemTitle(
    of === 'plugin' && issue.scope === 'problem'
      ? (issue.problem_id ?? null)
      : null,
  );
  const contest = issue.contest_title ?? `#${issue.contest_id}`;
  const label = issue.label ?? String(issue.problem_id ?? '');
  switch (issue.scope) {
    case 'plugin':
      return t('admin.configIssues.siteWide', { config });
    case 'contest':
      return of === 'plugin'
        ? t('admin.configIssues.inContest', { config, contest })
        : t('admin.configIssues.onContest', { config });
    case 'contest_problem':
      return of === 'plugin'
        ? t('admin.configIssues.forContestProblem', {
            config,
            problem: label,
            contest,
          })
        : of === 'contest'
          ? t('admin.configIssues.forProblem', { config, problem: label })
          : t('admin.configIssues.inContest', { config, contest });
    case 'problem':
      return of === 'plugin'
        ? t('admin.configIssues.forProblem', { config, problem: problemTitle })
        : t('admin.configIssues.onProblem', { config });
  }
}

/**
 * Configs their plugins find something wrong with, each with where it is set
 * and what is wrong with it, in the UI language.
 */
export function ConfigIssueList({
  issues,
  of,
}: {
  issues: readonly IncompatibleConfig[];
  of: ConfigIssuesOf;
}) {
  const { lookup } = useTranslation();
  const pluginText = usePluginText();
  const problemText = useFieldProblemText();
  const fieldName = useFieldName();
  /** The config as its settings form names it: its plugin and its tab. */
  function configName(issue: IncompatibleConfig, schema?: JsonSchema) {
    const title = pluginText(
      pluginKeys.configTitle(issue.plugin_id, issue.namespace),
      schema?.title ?? issue.namespace,
    );
    return `${pluginName(lookup, issue.plugin_id)} › ${title}`;
  }
  return (
    <ShowMoreList items={issues} step={10} buttonClassName={SHOW_MORE}>
      {(shown) => (
        <ul className="space-y-2">
          {shown.map((issue) => {
            const schema = (issue.json_schema ?? undefined) as
              | JsonSchema
              | undefined;
            const config = configName(issue, schema);
            // A field the schema no longer names reads as its raw path.
            const field = (path: string) =>
              schema
                ? fieldName(
                    {
                      pluginId: issue.plugin_id,
                      namespace: issue.namespace,
                      schema,
                    },
                    path.replace(/\[(\d+)\]/g, '.$1'),
                  )
                : path;
            return (
              <li
                key={`${issue.scope}/${issue.ref_id}/${issue.plugin_id}/${issue.namespace}`}
              >
                <span className="font-medium">
                  <ConfigPlace issue={issue} of={of} config={config} />
                </span>
                <ShowMoreList
                  items={issue.errors}
                  limit={3}
                  buttonClassName={SHOW_MORE}
                >
                  {(errors) => (
                    <ul className="list-disc pl-5">
                      {errors.map((error) => (
                        <li key={`${error.path}:${error.message}`}>
                          {error.path ? (
                            <span className="font-medium">
                              {field(error.path)}
                            </span>
                          ) : null}
                          {error.path ? ': ' : null}
                          {problemText(serverProblem(error))}
                        </li>
                      ))}
                    </ul>
                  )}
                </ShowMoreList>
              </li>
            );
          })}
        </ul>
      )}
    </ShowMoreList>
  );
}
