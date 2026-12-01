import { join, resolve } from 'node:path';
import { test } from 'node:test';

import { RuleTester } from 'eslint';

import boundaries from './boundaries.js';

const root = resolve(import.meta.dirname, '..');
const at = (path: string) => join(root, path);

const tester = new RuleTester();
const rule = boundaries.rules['import-boundary'];

const web = at('packages/web/src/routes/page.tsx');
const sdk = at('packages/web-sdk/src/ui/button.tsx');
const ioi = at('plugins/ioi/frontend/src/index.tsx');

test('imports cross the web, SDK and plugin boundaries only by the SDK', () => {
  tester.run('import-boundary', rule, {
    valid: [
      { filename: web, code: "import { x } from '@broccoli/web-sdk/ui';" },
      { filename: web, code: "import { x } from '../lib/x';" },
      { filename: web, code: "import { x } from '../../plugins/shared-deps';" },
      { filename: sdk, code: "import { x } from '../utils';" },
      { filename: ioi, code: "import { x } from '@broccoli/web-sdk/api';" },
      { filename: ioi, code: "import '@broccoli/web-sdk/plugin.css';" },
      { filename: ioi, code: "import { x } from './lib/score';" },
      { filename: ioi, code: "import { useState } from 'react';" },
      { filename: ioi, code: "const m = import('./lazy');" },
    ],
    invalid: [
      {
        filename: web,
        code: "import { IoiView } from '@broccoli/plugin-ioi';",
        errors: [{ messageId: 'hostImportsPlugin' }],
      },
      {
        filename: web,
        code: "import { x } from '../../../../plugins/ioi/frontend/src/x';",
        errors: [{ messageId: 'hostImportsPlugin' }],
      },
      {
        filename: sdk,
        code: "export { x } from '../../../web/src/lib/x';",
        errors: [{ messageId: 'sdkImportsWeb' }],
      },
      {
        filename: sdk,
        code: "import { x } from '@broccoli/web';",
        errors: [{ messageId: 'sdkImportsWeb' }],
      },
      {
        filename: ioi,
        code: "import { x } from '@broccoli/web-sdk/ui/button';",
        errors: [{ messageId: 'pluginImportsHost' }],
      },
      {
        filename: ioi,
        code: "import { x } from '@broccoli/web-sdk/nope';",
        errors: [{ messageId: 'pluginImportsHost' }],
      },
      {
        filename: ioi,
        code: "import { x } from '@broccoli/web';",
        errors: [{ messageId: 'pluginImportsHost' }],
      },
      {
        filename: ioi,
        code: "export * from '@broccoli/plugin-icpc';",
        errors: [{ messageId: 'pluginImportsHost' }],
      },
      {
        filename: ioi,
        code: "import { x } from '../../../icpc/frontend/src/x';",
        errors: [{ messageId: 'pluginEscapes' }],
      },
      {
        filename: ioi,
        code: "const m = import('../../../../packages/web/src/lib/x');",
        errors: [{ messageId: 'pluginEscapes' }],
      },
    ],
  });
});

const ioiCheck = at('plugins/ioi/frontend/e2e/scoreboard.spec.ts');

test("a plugin's browser checks reach the host only through its browser harness", () => {
  tester.run('import-boundary', rule, {
    valid: [
      {
        filename: ioiCheck,
        code: "import { mockApi } from '../../../../packages/web/e2e/api';",
      },
      {
        filename: ioiCheck,
        code: "import fixture from '../../../../packages/web/e2e/fixture-plugin.json';",
      },
      { filename: ioiCheck, code: "import { routes } from './routes';" },
    ],
    invalid: [
      {
        filename: ioi,
        code: "import { mockApi } from '../../../../packages/web/e2e/api';",
        errors: [{ messageId: 'pluginEscapes' }],
      },
      {
        filename: ioiCheck,
        code: "import { x } from '../../../../packages/web/src/lib/x';",
        errors: [{ messageId: 'pluginEscapes' }],
      },
      {
        filename: ioiCheck,
        code: "import { x } from '../../../icpc/frontend/e2e/routes';",
        errors: [{ messageId: 'pluginEscapes' }],
      },
    ],
  });
});
