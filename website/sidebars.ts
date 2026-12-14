import type { SidebarsConfig } from '@docusaurus/plugin-content-docs';

const sidebars: SidebarsConfig = {
  docs: [
    'intro',
    'downloads',
    {
      type: 'category',
      label: 'Using Broccoli',
      collapsed: false,
      items: ['cli/contestant', 'plugins/printing', 'plugins/balloons'],
    },
    {
      type: 'category',
      label: 'Running contests',
      collapsed: false,
      items: [
        'running-contests/contest-setup',
        {
          type: 'category',
          label: 'Contest formats',
          collapsed: false,
          items: [
            'running-contests/contest-formats/icpc',
            'running-contests/contest-formats/ioi',
            'plugins/codelink-qualifier',
            'plugins/codelink-bracket',
          ],
        },
        'running-contests/importing-problems',
        'running-contests/communication-problems',
        'running-contests/pragmas',
        'running-contests/checking-output',
        'running-contests/accounts',
        'running-contests/admin-lists',
        'running-contests/plugin-settings',
        'running-contests/contest-day-operations',
        'running-contests/pausing-a-contest',
        'running-contests/contestant-time',
        'running-contests/integrity-review',
        'running-contests/similarity-check',
        {
          type: 'category',
          label: 'Broadcast',
          collapsed: false,
          items: [
            'running-contests/broadcast/setup',
            'running-contests/broadcast/director-console',
            'running-contests/broadcast/mc-tablet',
          ],
        },
        'running-contests/archives',
      ],
    },
    {
      type: 'category',
      label: 'Building plugins',
      collapsed: false,
      items: [
        'building-plugins/getting-started',
        'building-plugins/routes',
        'building-plugins/run-feeds',
        'building-plugins/board-feeds',
        'building-plugins/configuration',
        'building-plugins/live-updates',
        'building-plugins/archives',
        'building-plugins/translations',
        'building-plugins/package-formats',
        'building-plugins/screen-pages',
      ],
    },
    {
      type: 'category',
      label: 'Internals',
      collapsed: false,
      items: [
        'internals/judging',
        'internals/judging-lifecycle',
        'internals/message-queue',
        'internals/live-updates',
        'internals/plugin-distribution',
        'internals/plugin-execution',
        'internals/plugin-database',
        'internals/schema-migrations',
        'internals/visibility',
        'internals/authentication',
        'internals/performance',
        'internals/sandbox-overhead',
      ],
    },
  ],
};

export default sidebars;
