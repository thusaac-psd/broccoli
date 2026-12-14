// An OBS Studio scene collection for a contest's broadcast: what "Scene
// Collection → Import" reads. The overlay is a browser source the size of
// the canvas, on the program scene alone and on the studio scene over the
// cameras the crew adds below it. The dock finds both scenes by name.

export interface SceneCollectionInput {
  /** The collection's name in OBS. */
  name: string;
  /** Scene names, in the crew's language. */
  scenes: { program: string; studio: string; check: string };
  /** Source names. */
  sources: { overlay: string; check: string };
  programUrl: string;
  checkUrl: string;
  /** Makes the ids OBS keys sources by; `crypto.randomUUID` in a browser. */
  uuid: () => string;
}

const WIDTH = 1920;
const HEIGHT = 1080;

function browserSource(name: string, uuid: string, url: string) {
  return {
    id: 'browser_source',
    versioned_id: 'browser_source',
    name,
    uuid,
    enabled: true,
    flags: 0,
    mixers: 0,
    muted: false,
    volume: 1,
    settings: {
      url,
      width: WIDTH,
      height: HEIGHT,
      fps_custom: true,
      fps: 30,
      // The page draws its own transparent background.
      css: '',
      reroute_audio: false,
      // Kept running while another scene is on, so a cut back is instant
      // and the overlay keeps reporting.
      shutdown: false,
      restart_when_active: false,
    },
  };
}

function scene(name: string, uuid: string, source: string, sourceUuid: string) {
  return {
    id: 'scene',
    versioned_id: 'scene',
    name,
    uuid,
    enabled: true,
    flags: 0,
    mixers: 0,
    muted: false,
    volume: 1,
    settings: {
      custom_size: false,
      id_counter: 1,
      items: [
        {
          id: 1,
          name: source,
          source_uuid: sourceUuid,
          visible: true,
          // Locked, so a stray drag never moves the overlay off its frame.
          locked: true,
          pos: { x: 0, y: 0 },
          rot: 0,
          scale: { x: 1, y: 1 },
          align: 5,
          bounds_type: 0,
          bounds_align: 0,
          bounds: { x: 0, y: 0 },
          crop_left: 0,
          crop_top: 0,
          crop_right: 0,
          crop_bottom: 0,
        },
      ],
    },
  };
}

/** The collection, as the JSON OBS imports. */
export function sceneCollection(input: SceneCollectionInput) {
  const overlay = input.uuid();
  const check = input.uuid();
  return {
    name: input.name,
    current_scene: input.scenes.program,
    current_program_scene: input.scenes.program,
    scene_order: [
      { name: input.scenes.program },
      { name: input.scenes.studio },
      { name: input.scenes.check },
    ],
    sources: [
      browserSource(input.sources.overlay, overlay, input.programUrl),
      browserSource(input.sources.check, check, input.checkUrl),
      scene(input.scenes.program, input.uuid(), input.sources.overlay, overlay),
      // The same overlay source, so one page draws both scenes and a cut
      // between them never reloads it.
      scene(input.scenes.studio, input.uuid(), input.sources.overlay, overlay),
      scene(input.scenes.check, input.uuid(), input.sources.check, check),
    ],
    groups: [],
    transitions: [],
    quick_transitions: [],
    modules: {},
  };
}

/** A file name OBS and every system accept. */
export function collectionFileName(contestId: number): string {
  return `broccoli-contest-${contestId}-broadcast.json`;
}
