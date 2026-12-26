// An OBS Studio scene collection for a contest's broadcast: what "Scene
// Collection → Import" reads. One overlay browser source the size of the
// canvas is shared by every scene that shows it, so a cut between them never
// reloads the page. Scene and source names are fixed English names in every
// language, since the dock finds the scenes by name.
//
// Written for OBS Studio 32. Source kinds were checked against its source:
// a kind the importing OBS does not have still loads, as a source OBS marks
// missing, and the rest of the collection works.

import { FRAME_RATE } from '@broccoli/web-sdk/motion';

/** The system the OBS machine runs: it decides the capture source kinds. */
export type ObsSystem = 'windows' | 'macos' | 'linux';

export const OBS_SYSTEMS: readonly ObsSystem[] = ['windows', 'macos', 'linux'];

/** The most cameras the collection lays out sources for. */
export const MAX_CAMERAS = 3;

/** The OBS version the collection is written for. */
export const OBS_VERSION = '32';

/** The collection's scene names. The dock matches `program` and `desk`. */
export const SCENE_NAMES = {
  program: 'Program',
  programWithDesk: 'Program with desk',
  desk: 'Desk',
  twoShot: 'Desk two-shot',
  break: 'Break',
  check: 'Check',
} as const;

export const SOURCE_NAMES = {
  overlay: 'Broccoli overlay',
  check: 'Broccoli check card',
  camera: (n: number) => `Camera ${n}`,
  mic: 'Desk mic',
  music: 'Break music',
  frame: 'Desk frame',
} as const;

const CAMERA_KIND: Record<ObsSystem, string> = {
  windows: 'dshow_input',
  macos: 'macos-avcapture',
  linux: 'v4l2_input',
};

const MIC_KIND: Record<ObsSystem, string> = {
  windows: 'wasapi_input_capture',
  macos: 'coreaudio_input_capture',
  linux: 'pulse_input_capture',
};

export interface SceneCollectionInput {
  /** The collection's name in OBS. */
  name: string;
  system: ObsSystem;
  /** Cameras at the desk, from 0 to `MAX_CAMERAS`. */
  cameras: number;
  /** Whether the desk has a mic. */
  mic: boolean;
  /**
   * The name OBS gives its cut transition in the crew's language, which the
   * collection starts on. An OBS in another language starts on its fade.
   */
  cutName: string;
  programUrl: string;
  checkUrl: string;
  /** Makes the ids OBS keys sources by; `randomUuid` in a browser. */
  uuid: () => string;
}

/** The base canvas every item of the collection is placed on. */
export const CANVAS = { width: 1920, height: 1080 } as const;

const WIDTH = CANVAS.width;
const HEIGHT = CANVAS.height;

// OBS's `obs_bounds_type` and alignment flags.
const BOUNDS_NONE = 0;
const BOUNDS_SCALE_OUTER = 3;
const ALIGN_CENTER = 0;
const ALIGN_TOP_LEFT = 5;

// The desk picture on "Program with desk": in the ticker's column, below its
// eight rows and above the bottom bar, so it covers neither.
const PIP = { x: 1376, y: 674, width: 480, height: 270, frame: 4 };

interface Source {
  id: string;
  name: string;
  uuid: string;
}

function source(
  id: string,
  versionedId: string,
  name: string,
  uuid: string,
  settings: Record<string, unknown>,
  extra: Record<string, unknown> = {},
) {
  return {
    id,
    versioned_id: versionedId,
    name,
    uuid,
    enabled: true,
    flags: 0,
    mixers: 0xff,
    muted: false,
    volume: 1,
    settings,
    ...extra,
  };
}

/**
 * A browser source drawing `url`. With `audio`, OBS takes the page's sound
 * into its own mix (Control audio via OBS), so a tone or clip the page plays
 * is heard on the stream and on OBS's meters.
 */
function browserSource(
  name: string,
  uuid: string,
  url: string,
  audio: boolean,
) {
  return source('browser_source', 'browser_source', name, uuid, {
    url,
    width: WIDTH,
    height: HEIGHT,
    // Drawn at the rate the overlay's motion is planned for.
    fps_custom: true,
    fps: FRAME_RATE,
    // The page draws its own transparent background.
    css: '',
    reroute_audio: audio,
    // Kept running while another scene is on, so a cut back is instant
    // and the overlay keeps reporting.
    shutdown: false,
    restart_when_active: false,
  });
}

interface Place {
  x: number;
  y: number;
  width: number;
  height: number;
}

const FULL: Place = { x: 0, y: 0, width: WIDTH, height: HEIGHT };

/** A scene item; with `place`, the source fills it and is cropped to it. */
function item(id: number, of: Source, place: Place | null, locked: boolean) {
  return {
    id,
    name: of.name,
    source_uuid: of.uuid,
    visible: true,
    locked,
    pos: { x: place?.x ?? 0, y: place?.y ?? 0 },
    rot: 0,
    scale: { x: 1, y: 1 },
    align: ALIGN_TOP_LEFT,
    bounds_type: place ? BOUNDS_SCALE_OUTER : BOUNDS_NONE,
    bounds_align: ALIGN_CENTER,
    bounds: { x: place?.width ?? 0, y: place?.height ?? 0 },
    crop_to_bounds: place !== null,
    crop_left: 0,
    crop_top: 0,
    crop_right: 0,
    crop_bottom: 0,
  };
}

/** What a scene shows, bottom first: a source and where it goes. */
type Layer = { of: Source; place: Place | null; locked?: boolean };

function scene(name: string, uuid: string, layers: Layer[]) {
  return source('scene', 'scene', name, uuid, {
    custom_size: false,
    id_counter: layers.length,
    items: layers.map((layer, index) =>
      // The overlay is locked, so a stray drag never moves it off its frame.
      item(index + 1, layer.of, layer.place, layer.locked ?? false),
    ),
  });
}

/** The collection, as the JSON OBS imports. */
export function sceneCollection(input: SceneCollectionInput) {
  const cameras = Math.max(0, Math.min(MAX_CAMERAS, Math.floor(input.cameras)));
  const named = (id: string, name: string): Source => ({
    id,
    name,
    uuid: input.uuid(),
  });
  const overlay = named('browser_source', SOURCE_NAMES.overlay);
  const check = named('browser_source', SOURCE_NAMES.check);
  const cams = Array.from({ length: cameras }, (_, i) =>
    named(CAMERA_KIND[input.system], SOURCE_NAMES.camera(i + 1)),
  );
  const mic = input.mic
    ? named(MIC_KIND[input.system], SOURCE_NAMES.mic)
    : null;
  const music = named('ffmpeg_source', SOURCE_NAMES.music);
  const frame =
    cams.length > 0 ? named('color_source', SOURCE_NAMES.frame) : null;

  const onTop: Layer = { of: overlay, place: null, locked: true };
  // The mic is in every scene with the desk, and in no other, so a break or
  // the check card is silent of the desk without anyone muting it.
  const withMic = (layers: Layer[]): Layer[] =>
    mic ? [...layers, { of: mic, place: null }] : layers;
  const [cam1, cam2] = cams;

  const scenes: { name: string; layers: Layer[] }[] = [
    { name: SCENE_NAMES.program, layers: withMic([onTop]) },
  ];
  if (cam1 && frame) {
    const { x, y, width, height, frame: edge } = PIP;
    scenes.push({
      name: SCENE_NAMES.programWithDesk,
      layers: withMic([
        onTop,
        {
          of: frame,
          place: {
            x: x - edge,
            y: y - edge,
            width: width + 2 * edge,
            height: height + 2 * edge,
          },
        },
        { of: cam1, place: { x, y, width, height } },
      ]),
    });
  }
  // Written with no camera too, for the crew to put their own below the
  // overlay.
  scenes.push({
    name: SCENE_NAMES.desk,
    layers: withMic([...(cam1 ? [{ of: cam1, place: FULL }] : []), onTop]),
  });
  if (cam1 && cam2) {
    const half = WIDTH / 2;
    scenes.push({
      name: SCENE_NAMES.twoShot,
      layers: withMic([
        { of: cam1, place: { x: 0, y: 0, width: half, height: HEIGHT } },
        { of: cam2, place: { x: half, y: 0, width: half, height: HEIGHT } },
        onTop,
      ]),
    });
  }
  // The console puts a slate on the overlay for a break.
  scenes.push({
    name: SCENE_NAMES.break,
    layers: [onTop, { of: music, place: null }],
  });
  scenes.push({
    name: SCENE_NAMES.check,
    layers: [{ of: check, place: null, locked: true }],
  });

  return {
    name: input.name,
    current_scene: SCENE_NAMES.program,
    current_program_scene: SCENE_NAMES.program,
    scene_order: scenes.map(({ name }) => ({ name })),
    sources: [
      browserSource(overlay.name, overlay.uuid, input.programUrl, true),
      browserSource(check.name, check.uuid, input.checkUrl, false),
      // No device chosen: the crew picks it once in the source's properties.
      // A third camera is in no scene, for the crew to place.
      ...cams.map((cam) => source(cam.id, cam.id, cam.name, cam.uuid, {})),
      ...(mic
        ? [source(mic.id, mic.id, mic.name, mic.uuid, { device_id: 'default' })]
        : []),
      // No file: the crew picks one, and nothing is fetched. Muted until
      // they want it.
      source(
        music.id,
        music.id,
        music.name,
        music.uuid,
        { is_local_file: true, local_file: '', looping: true },
        { muted: true },
      ),
      ...(frame
        ? [
            source(frame.id, 'color_source_v3', frame.name, frame.uuid, {
              // OBS reads colours as 0xAABBGGRR: the overlay's ink.
              color: 0xff18120f,
              width: PIP.width + 2 * PIP.frame,
              height: PIP.height + 2 * PIP.frame,
            }),
          ]
        : []),
      ...scenes.map(({ name, layers }) => scene(name, input.uuid(), layers)),
    ],
    groups: [],
    current_transition: input.cutName,
    transition_duration: 300,
    transitions: [],
    quick_transitions: [],
    modules: {},
  };
}

/** A file name OBS and every system accept. */
export function collectionFileName(
  contestId: number,
  machine: 'main' | 'backup',
): string {
  return `broccoli-contest-${contestId}-obs-${machine}.json`;
}
