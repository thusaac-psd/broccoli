// Ships the capture agent's install script with the plugin's web assets, so
// a contestant machine downloads it from the contest's own server at
// /assets/studio/capture-install.sh.
import { copyFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = dirname(dirname(fileURLToPath(import.meta.url)));
copyFileSync(
  join(root, '..', 'capture', 'install.sh'),
  join(root, 'dist', 'capture-install.sh'),
);
