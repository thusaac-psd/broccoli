import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Label,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Switch,
} from '@broccoli/web-sdk/ui';
import { randomUuid } from '@broccoli/web-sdk/utils';
import { Download } from 'lucide-react';
import { useId, useState } from 'react';

import {
  collectionFileName,
  MAX_CAMERAS,
  OBS_SYSTEMS,
  OBS_VERSION,
  type ObsSystem,
  sceneCollection,
} from './obs.ts';

/** The system this browser runs on: the likeliest one for OBS too. */
function thisSystem(): ObsSystem {
  const agent = navigator.userAgent;
  if (/Windows/.test(agent)) return 'windows';
  if (/Mac OS X|Macintosh/.test(agent)) return 'macos';
  return 'linux';
}

/** The OBS machines a desk runs: the one on air and its spare. */
const MACHINES = ['main', 'backup'] as const;
type ObsMachine = (typeof MACHINES)[number];

const CAMERA_COUNTS = Array.from({ length: MAX_CAMERAS + 1 }, (_, n) => n);

/**
 * The OBS scene collection download: the crew says what the desk has, and
 * the file lays out its scenes and sources.
 */
export function ObsExport({
  contestId,
  label,
  addresses,
}: {
  contestId: number;
  label: string;
  /** What each OBS machine opens: every source reports under its machine's
      own name, so one going silent is never hidden by the other. */
  addresses: Record<ObsMachine, { programUrl: string; checkUrl: string }>;
}) {
  const { t } = useTranslation();
  const machineId = useId();
  const systemId = useId();
  const camerasId = useId();
  const micId = useId();
  const [machine, setMachine] = useState<ObsMachine>('main');
  const [system, setSystem] = useState<ObsSystem>(thisSystem);
  const [cameras, setCameras] = useState(1);
  const [mic, setMic] = useState(true);

  const download = () => {
    const collection = sceneCollection({
      name: t(`studio.setup.obs.collection.${machine}`, { label }),
      system,
      cameras,
      mic,
      cutName: t('studio.setup.obs.cutName'),
      ...addresses[machine],
      uuid: () => randomUuid(),
    });
    const blob = new Blob([JSON.stringify(collection, null, 2)], {
      type: 'application/json',
    });
    const link = document.createElement('a');
    link.href = URL.createObjectURL(blob);
    link.download = collectionFileName(contestId, machine);
    link.click();
    // Revoked once the browser has long started the download, never before.
    window.setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
  };

  const systemName: Record<ObsSystem, string> = {
    windows: t('studio.setup.obs.windows'),
    macos: t('studio.setup.obs.macos'),
    linux: t('studio.setup.obs.linux'),
  };

  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-end gap-4">
        <div className="flex flex-col gap-1">
          <Label htmlFor={machineId}>{t('studio.setup.obs.machine')}</Label>
          <Select
            value={machine}
            onValueChange={(next) => setMachine(next as ObsMachine)}
          >
            <SelectTrigger
              id={machineId}
              className="w-36"
              data-testid="obs-machine"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {MACHINES.map((each) => (
                <SelectItem key={each} value={each}>
                  {t(`studio.setup.obs.machines.${each}`)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <div className="flex flex-col gap-1">
          <Label htmlFor={systemId}>{t('studio.setup.obs.system')}</Label>
          <Select
            value={system}
            onValueChange={(next) => setSystem(next as ObsSystem)}
          >
            <SelectTrigger
              id={systemId}
              className="w-36"
              data-testid="obs-system"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {OBS_SYSTEMS.map((each) => (
                <SelectItem key={each} value={each}>
                  {systemName[each]}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <div className="flex flex-col gap-1">
          <Label htmlFor={camerasId}>{t('studio.setup.obs.cameras')}</Label>
          <Select
            value={String(cameras)}
            onValueChange={(next) => setCameras(Number(next))}
          >
            <SelectTrigger
              id={camerasId}
              className="w-24"
              data-testid="obs-cameras"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {CAMERA_COUNTS.map((n) => (
                <SelectItem key={n} value={String(n)}>
                  {String(n)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <div className="flex h-9 items-center gap-2">
          <Switch id={micId} checked={mic} onCheckedChange={setMic} />
          <Label htmlFor={micId}>{t('studio.setup.obs.mic')}</Label>
        </div>
        <Button type="button" onClick={download} data-testid="download-obs">
          <Download />
          {t('studio.setup.obs.download')}
        </Button>
      </div>
      <ul className="flex list-disc flex-col gap-1 pl-4 text-xs text-muted-foreground">
        <li>{t('studio.setup.obs.hint', { version: OBS_VERSION })}</li>
        <li>{t('studio.setup.obs.canvas')}</li>
        <li>{t('studio.setup.obs.scenes')}</li>
        <li>{t('studio.setup.obs.stream')}</li>
      </ul>
    </div>
  );
}
